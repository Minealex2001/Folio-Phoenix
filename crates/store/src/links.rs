//! Link index: which block links to which page, and which external URLs a block holds.
//!
//! # Stored link forms (all from the old Flutter app, see `FolioApp/lib`)
//!
//! * `[@Title](folio://open/<pageId>)` — the `@` mention (`block_editor_state.dart`, `_insertMention`).
//!   The id is URI-component encoded (`folio_internal_link.dart`). Links are BY ID: a rename
//!   never needs a rewrite, only the visible label of old links goes stale.
//! * `[any label](folio://open/<pageId>)` — "mention page" command, link toolbar, paste-as-link.
//! * a bare `folio://open/<pageId>` anywhere in the text (the old backlink scan matched the regex
//!   `folio://[^\s)"]+` over the raw block text, code spans included).
//! * a `child_page` block: `text` is the id of the child page (`vault_session.backlinkPagesFor`).
//! * a `pageEmbed` block («Página incrustada», new in this app): `text` is JSON with `pageId`. It
//!   counts as a link (kind `Link`) to the page it shows.
//! * external links: `[label](https://…)` and bare `https://…` in the text, and the `url`
//!   field of bookmark / embed / video blocks (kept in `blocks.extra`). They go to `link_urls`.
//!
//! The old app has no "link to page" block type (Notion's `link_to_page` is imported as a
//! bookmark to notion.so, i.e. an external URL), so there is no fourth page-link form.
//!
//! # Schema (created lazily, NOT a numbered migration)
//!
//! [`ensure_links_schema`] runs at every open and does `CREATE ... IF NOT EXISTS` for the tables
//! below. When the migration numbers are free, fold the same SQL into a numbered migration and
//! keep the `IF NOT EXISTS` forms harmless. Nothing here is needed to read the rest of the
//! notebook, and the whole index can be dropped and rebuilt at any time (`rebuild_link_index`).
//!
//! * `links(block_seq, target, kind, snippet)` — one row per (block, linked page).
//! * `link_urls(block_seq, url)` — external URLs per block.
//! * `link_meta` — `built` = `1` once a full build finished.
//! * `link_dirty(block_seq)` — blocks to (re)index. Triggers on `blocks` fill it when a block
//!   that can contain a link is inserted or changes (text, kind or extra); a delete trigger
//!   removes the block's rows directly. The write paths of the store ([`process_dirty`]) index
//!   those blocks inside the same transaction, so the index is current when the commit returns.
//!   Writes that bypass them (the v1 import) leave rows in `link_dirty`; [`Store::links_sync`]
//!   or the full build picks them up.
//!
//! Page state (title, trashed, missing) is never copied into the index: queries join `pages`,
//! so renames, trash and restore need no index update.

use crate::roles::Action;
use folio_i18n::tr;

use std::collections::{HashMap, HashSet, VecDeque};

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};

use crate::search::fts_query;
use crate::store::Store;

// ---------------------------------------------------------------------------- types

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LinkKind {
    /// `[@Title](folio://open/id)`.
    Mention,
    /// A Markdown link to a page or a bare `folio://open/id`.
    Link,
    /// A `child_page` block.
    Child,
}

impl LinkKind {
    fn code(self) -> i64 {
        match self {
            LinkKind::Mention => 0,
            LinkKind::Link => 1,
            LinkKind::Child => 2,
        }
    }
    fn from_code(c: i64) -> Self {
        match c {
            0 => LinkKind::Mention,
            2 => LinkKind::Child,
            _ => LinkKind::Link,
        }
    }
}

/// A link to a page found in one block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageLink {
    pub target: String,
    pub kind: LinkKind,
    /// Plain text of the block around the link (empty for `child_page` blocks).
    pub snippet: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Extracted {
    pub pages: Vec<PageLink>,
    /// External URLs, in order, without repeats.
    pub urls: Vec<String>,
}

/// One link into a page, from one block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BacklinkRef {
    pub block_id: String,
    pub kind: LinkKind,
    pub snippet: String,
}

/// The links into a page that come from one source page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BacklinkGroup {
    pub page_id: String,
    pub title: String,
    pub emoji: Option<String>,
    /// The source page is in the trash (still listed, after the live ones).
    pub trashed: bool,
    pub links: Vec<BacklinkRef>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetState {
    Live,
    Trashed,
    Missing,
}

/// A link out of a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutgoingLink {
    pub target: String,
    /// `None` when the target page does not exist.
    pub title: Option<String>,
    pub emoji: Option<String>,
    pub state: TargetState,
    pub block_id: String,
    pub kind: LinkKind,
    pub snippet: String,
}

/// A link whose target is missing or in the trash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrokenLink {
    pub source_page: String,
    pub source_title: String,
    pub block_id: String,
    pub target: String,
    pub state: TargetState,
    pub kind: LinkKind,
    pub snippet: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalUrl {
    pub block_id: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnlinkedMention {
    pub page_id: String,
    pub title: String,
    pub emoji: Option<String>,
    pub block_id: String,
    pub snippet: String,
    /// The block is inline text, so «Enlazar» can turn the mention into a link (not a canvas, a table…).
    pub linkable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphNode {
    pub id: String,
    pub title: String,
    pub emoji: Option<String>,
    pub parent_id: Option<String>,
    /// Distinct live pages this page links to.
    pub out_links: u32,
    /// Distinct live pages that link here.
    pub in_links: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphEdge {
    pub from: String,
    pub to: String,
    /// Number of blocks of `from` that link to `to`.
    pub weight: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Graph {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinkIndexStatus {
    /// A full build finished (partial results before that).
    pub built: bool,
    /// Blocks waiting to be indexed.
    pub dirty: i64,
    pub links: i64,
    pub urls: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinkBuildReport {
    pub blocks_scanned: i64,
    pub blocks_with_links: i64,
    pub links: i64,
    pub urls: i64,
}

// ---------------------------------------------------------------------- extraction

/// The page id of a `folio://open/<id>` URI (`folioPageIdFromFolioUri` of the old app): scheme and
/// host compare case-insensitively, exactly one path segment, percent-decoded; a query or fragment
/// is ignored.
pub fn parse_folio_uri(s: &str) -> Option<String> {
    let s = s.trim();
    const P: &str = "folio://open/";
    if !s.get(..P.len())?.eq_ignore_ascii_case(P) {
        return None;
    }
    let rest = &s[P.len()..];
    let seg = &rest[..rest.find(['?', '#']).unwrap_or(rest.len())];
    if seg.is_empty() || seg.contains('/') {
        return None;
    }
    let id = percent_decode(seg);
    (!id.is_empty()).then_some(id)
}

/// `folio://open/<id>` with the id encoded like Dart's `Uri.encodeComponent`.
pub fn folio_page_uri(page_id: &str) -> String {
    let mut out = String::from("folio://open/");
    for b in page_id.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let h = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok());
            if let Some(v) = h {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

fn is_punct(c: char) -> bool {
    c.is_ascii_punctuation()
}

/// For `[` at `i`: (label_end, dest_start, dest_end, after). Same shape as folio-core's parser.
fn find_link(chars: &[char], i: usize) -> Option<(usize, usize, usize, usize)> {
    let end = chars.len();
    let mut depth = 0usize;
    let mut j = i + 1;
    let mut close = None;
    while j < end {
        match chars[j] {
            '\\' if j + 1 < end && is_punct(chars[j + 1]) => {
                j += 2;
                continue;
            }
            '[' => depth += 1,
            ']' => {
                if depth == 0 {
                    close = Some(j);
                    break;
                }
                depth -= 1;
            }
            _ => {}
        }
        j += 1;
    }
    let close = close?;
    if close + 1 >= end || chars[close + 1] != '(' {
        return None;
    }
    let ds = close + 2;
    let mut pd = 0usize;
    let mut k = ds;
    while k < end {
        match chars[k] {
            '\\' if k + 1 < end && is_punct(chars[k + 1]) => {
                k += 2;
                continue;
            }
            '(' => pd += 1,
            ')' => {
                if pd == 0 {
                    return Some((close, ds, k, k + 1));
                }
                pd -= 1;
            }
            _ => {}
        }
        k += 1;
    }
    None
}

fn clean_dest(raw: &[char]) -> String {
    let s: String = raw.iter().collect();
    let mut s = s.trim().to_string();
    if s.starts_with('<') {
        if let Some(p) = s.find('>') {
            s = s[1..p].to_string();
        }
    } else if let Some(p) = s.find(char::is_whitespace) {
        s.truncate(p); // `url "title"`
    }
    s
}

fn starts_with_at(chars: &[char], i: usize, pat: &str) -> bool {
    let mut k = i;
    for p in pat.chars() {
        if k >= chars.len() || chars[k] != p {
            return false;
        }
        k += 1;
    }
    true
}

fn is_http(s: &str) -> bool {
    let l = s.get(..8).unwrap_or(s).to_ascii_lowercase();
    (l.starts_with("http://") && s.len() > 7) || (l.starts_with("https://") && s.len() > 8)
}

const SNIPPET_CHARS: usize = 160;

struct Scan {
    plain: Vec<char>,
    /// (target, kind, index into `plain` where the link text starts)
    pages: Vec<(String, LinkKind, usize)>,
    urls: Vec<String>,
}

/// One pass over a block's text: the readable text (link syntax reduced to its label) and the links.
fn scan(text: &str) -> Scan {
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    let mut s = Scan { plain: Vec::with_capacity(n), pages: Vec::new(), urls: Vec::new() };
    let mut i = 0;
    while i < n {
        let c = chars[i];
        match c {
            '\\' if i + 1 < n && is_punct(chars[i + 1]) => {
                s.plain.push(chars[i + 1]);
                i += 2;
            }
            '!' if i + 1 < n && chars[i + 1] == '[' => match find_link(&chars, i + 1) {
                Some((_, _, _, after)) => i = after, // an image: not a link, nothing to read
                None => {
                    s.plain.push('!');
                    i += 1;
                }
            },
            '[' => match find_link(&chars, i) {
                Some((le, ds, de, after)) => {
                    let dest = clean_dest(&chars[ds..de]);
                    let start = s.plain.len();
                    s.plain.extend(&chars[i + 1..le]);
                    if let Some(id) = parse_folio_uri(&dest) {
                        let label: String = chars[i + 1..le].iter().collect();
                        let kind = if label.trim_start().starts_with('@') { LinkKind::Mention } else { LinkKind::Link };
                        s.pages.push((id, kind, start));
                    } else if is_http(&dest) {
                        s.urls.push(dest);
                    }
                    i = after;
                }
                None => {
                    s.plain.push('[');
                    i += 1;
                }
            },
            'f' if starts_with_at(&chars, i, "folio://") => {
                let mut j = i;
                while j < n && !chars[j].is_whitespace() && chars[j] != ')' && chars[j] != '"' {
                    j += 1;
                }
                while j > i + 8 && matches!(chars[j - 1], '.' | ',' | ';' | ':' | '!' | '?') {
                    j -= 1;
                }
                let tok: String = chars[i..j].iter().collect();
                if let Some(id) = parse_folio_uri(&tok) {
                    s.pages.push((id, LinkKind::Link, s.plain.len()));
                }
                s.plain.extend(&chars[i..j]);
                i = j;
            }
            'h' | 'H' if (i == 0 || !chars[i - 1].is_alphanumeric()) && is_http_at(&chars, i) => {
                let mut j = i;
                while j < n && !chars[j].is_whitespace() && !matches!(chars[j], ')' | '"' | '<' | '>' | ']') {
                    j += 1;
                }
                while j > i + 8 && matches!(chars[j - 1], '.' | ',' | ';' | ':' | '!' | '?' | '\'') {
                    j -= 1;
                }
                let tok: String = chars[i..j].iter().collect();
                if is_http(&tok) {
                    s.urls.push(tok);
                }
                s.plain.extend(&chars[i..j]);
                i = j;
            }
            _ => {
                s.plain.push(c);
                i += 1;
            }
        }
    }
    s
}

fn is_http_at(chars: &[char], i: usize) -> bool {
    let lower = |k: usize| chars.get(k).map(|c| c.to_ascii_lowercase());
    let word: String = (0..4).filter_map(|d| lower(i + d)).collect();
    if word != "http" {
        return false;
    }
    starts_with_at(chars, i + 4, "://") || (lower(i + 4) == Some('s') && starts_with_at(chars, i + 5, "://"))
}

/// A readable window of `plain` around `pos`, whitespace collapsed, light inline markup removed.
fn snippet_around(plain: &[char], pos: usize) -> String {
    let n = plain.len();
    let (mut a, mut b) = (0, n);
    if n > SNIPPET_CHARS {
        a = pos.saturating_sub(SNIPPET_CHARS / 3).min(n - SNIPPET_CHARS);
        b = a + SNIPPET_CHARS;
    }
    let mut s = String::with_capacity(b - a + 4);
    let mut space = true;
    for &c in &plain[a..b] {
        if c.is_whitespace() {
            if !space {
                s.push(' ');
            }
            space = true;
        } else {
            s.push(c);
            space = false;
        }
    }
    let mut s = s.trim_end().to_string();
    if s.contains("={") {
        for name in folio_core::Ink::ALL.map(folio_core::Ink::id) {
            s = s.replace(&format!("~={{{name}}}"), "").replace(&format!("=={{{name}}}"), "");
        }
    }
    for m in ["**", "~~", "=~", "==", "`", "<u>", "</u>"] {
        if s.contains(m) {
            s = s.replace(m, "");
        }
    }
    if a > 0 {
        s.insert(0, '…');
    }
    if b < n {
        s.push('…');
    }
    s
}

/// Every link of one block. `kind` is the block kind, `text` its text, `extra_json` the raw
/// `extra` column (the `url` field of bookmark / embed / video blocks).
pub fn extract_links(kind: &str, text: &str, extra_json: Option<&str>) -> Extracted {
    let mut out = Extracted::default();
    let mut seen: HashSet<String> = HashSet::new();
    if kind == "child_page" {
        let id = text.trim();
        if !id.is_empty() && !id.contains(char::is_whitespace) {
            out.pages.push(PageLink { target: id.to_string(), kind: LinkKind::Child, snippet: String::new() });
            seen.insert(id.to_string());
        }
    } else if kind == PAGE_EMBED {
        let id = serde_json::from_str::<serde_json::Value>(text)
            .ok()
            .and_then(|v| v.get("pageId").and_then(|p| p.as_str().map(|s| s.trim().to_string())))
            .filter(|id| !id.is_empty());
        if let Some(id) = id {
            seen.insert(id.clone());
            out.pages.push(PageLink { target: id, kind: LinkKind::Link, snippet: tr!("store-link-embedded-page") });
        }
    } else if text.contains("://") {
        let s = scan(text);
        // A block kept as JSON (canvas, table…): the snippet is its readable text, never the JSON.
        let readable = (!is_inline_text(kind)).then(|| scan(&readable_text(kind, text)));
        for (target, k, pos) in s.pages {
            if seen.insert(target.clone()) {
                let snippet = match &readable {
                    // (around the link when it is in the readable text: a card's or a cell's)
                    Some(r) => snippet_around(&r.plain, r.pages.iter().find(|p| p.0 == target).map_or(0, |p| p.2)),
                    None => snippet_around(&s.plain, pos),
                };
                out.pages.push(PageLink { snippet, target, kind: k });
            }
        }
        for u in s.urls {
            if !out.urls.contains(&u) {
                out.urls.push(u);
            }
        }
    }
    if let Some(e) = extra_json.filter(|e| e.contains("\"url\"")) {
        if let Some(url) = serde_json::from_str::<serde_json::Value>(e)
            .ok()
            .and_then(|v| v.get("url").and_then(|u| u.as_str().map(|s| s.trim().to_string())))
        {
            if let Some(id) = parse_folio_uri(&url) {
                if seen.insert(id.clone()) {
                    let plain: Vec<char> = text.chars().collect();
                    out.pages.push(PageLink { target: id, kind: LinkKind::Link, snippet: snippet_around(&plain, 0) });
                }
            } else if is_http(&url) && !out.urls.contains(&url) {
                out.urls.push(url);
            }
        }
    }
    out
}

// -------------------------------------------------------------------------- schema

/// The «Página incrustada» block kind.
const PAGE_EMBED: &str = "pageEmbed";

const LINKS_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS link_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS links (
  block_seq INTEGER NOT NULL,           -- blocks.seq (stable for the block's lifetime)
  target    TEXT NOT NULL,              -- page id (may not exist: a broken link)
  kind      INTEGER NOT NULL,           -- 0 mention, 1 link, 2 child_page
  snippet   TEXT NOT NULL,
  PRIMARY KEY (block_seq, target)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS links_target ON links(target, block_seq);
CREATE TABLE IF NOT EXISTS link_urls (
  block_seq INTEGER NOT NULL,
  url       TEXT NOT NULL,
  PRIMARY KEY (block_seq, url)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS link_dirty (block_seq INTEGER PRIMARY KEY);
CREATE TRIGGER IF NOT EXISTS links_ai AFTER INSERT ON blocks
  WHEN new.kind IN ('child_page', 'pageEmbed') OR instr(new.text, '://') > 0 OR instr(new.extra, '\"url\"') > 0
BEGIN
  INSERT OR IGNORE INTO link_dirty(block_seq) VALUES (new.seq);
END;
CREATE TRIGGER IF NOT EXISTS links_au AFTER UPDATE OF text, kind, extra ON blocks
  WHEN new.kind IN ('child_page', 'pageEmbed') OR old.kind IN ('child_page', 'pageEmbed')
    OR instr(new.text, '://') > 0 OR instr(old.text, '://') > 0
    OR instr(new.extra, '\"url\"') > 0 OR instr(old.extra, '\"url\"') > 0
BEGIN
  INSERT OR IGNORE INTO link_dirty(block_seq) VALUES (new.seq);
END;
CREATE TRIGGER IF NOT EXISTS links_ad AFTER DELETE ON blocks BEGIN
  DELETE FROM links WHERE block_seq = old.seq;
  DELETE FROM link_urls WHERE block_seq = old.seq;
  DELETE FROM link_dirty WHERE block_seq = old.seq;
END;
";

/// Create the link tables and triggers if they are missing. Cheap when they exist (one lookup).
pub(crate) fn ensure_links_schema(conn: &Connection) -> Result<()> {
    let have: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE name IN ('link_meta','links','link_urls','link_dirty','links_ai','links_au','links_ad')",
        [],
        |r| r.get(0),
    )?;
    if have < 7 {
        conn.execute_batch(LINKS_SCHEMA)?;
    }
    // Triggers from before `pageEmbed` blocks counted as links: make them again, and index the
    // embeds already there.
    let ai: String = conn.query_row("SELECT sql FROM sqlite_master WHERE name = 'links_ai'", [], |r| r.get(0))?;
    if !ai.contains(PAGE_EMBED) {
        conn.execute_batch("DROP TRIGGER IF EXISTS links_ai; DROP TRIGGER IF EXISTS links_au;")?;
        conn.execute_batch(LINKS_SCHEMA)?;
        conn.execute("INSERT OR IGNORE INTO link_dirty(block_seq) SELECT seq FROM blocks WHERE kind = 'pageEmbed'", [])?;
        process_dirty(conn)?;
    }
    Ok(())
}

// -------------------------------------------------------------------- maintenance

const NEEDS_LINKS: &str = "(kind IN ('child_page', 'pageEmbed') OR instr(text, '://') > 0 OR instr(extra, '\"url\"') > 0)";

/// Rewrite the index rows of one block from its current content.
fn reindex_block(conn: &Connection, seq: i64) -> Result<(usize, usize)> {
    let row: Option<(String, String, Option<String>)> = conn
        .prepare_cached("SELECT kind, text, extra FROM blocks WHERE seq = ?1")?
        .query_row([seq], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?;
    let had = conn.prepare_cached("DELETE FROM links WHERE block_seq = ?1")?.execute([seq])?
        + conn.prepare_cached("DELETE FROM link_urls WHERE block_seq = ?1")?.execute([seq])?;
    let Some((kind, text, extra)) = row else { return Ok((0, had)) };
    let ex = extract_links(&kind, &text, extra.as_deref());
    if !ex.pages.is_empty() {
        let mut ins = conn.prepare_cached("INSERT OR REPLACE INTO links(block_seq, target, kind, snippet) VALUES (?1,?2,?3,?4)")?;
        for l in &ex.pages {
            ins.execute(params![seq, l.target, l.kind.code(), l.snippet])?;
        }
    }
    if !ex.urls.is_empty() {
        let mut ins = conn.prepare_cached("INSERT OR IGNORE INTO link_urls(block_seq, url) VALUES (?1,?2)")?;
        for u in &ex.urls {
            ins.execute(params![seq, u])?;
        }
    }
    Ok((ex.pages.len() + ex.urls.len(), had))
}

/// Index every block waiting in `link_dirty`. Called by the store's write paths inside their
/// transaction; a no-op (one empty `SELECT`) when the edited block holds no link.
pub(crate) fn process_dirty(conn: &Connection) -> Result<usize> {
    let mut total = 0;
    loop {
        let seqs: Vec<i64> = {
            let mut st = conn.prepare_cached("SELECT block_seq FROM link_dirty LIMIT 2000")?;
            st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        if seqs.is_empty() {
            return Ok(total);
        }
        let mut del = conn.prepare_cached("DELETE FROM link_dirty WHERE block_seq = ?1")?;
        for s in &seqs {
            reindex_block(conn, *s)?;
            del.execute([s])?;
        }
        total += seqs.len();
    }
}

fn set_meta(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute("INSERT OR REPLACE INTO link_meta(key, value) VALUES (?1, ?2)", params![key, value])?;
    Ok(())
}

impl Store {
    pub fn link_index_status(&self) -> Result<LinkIndexStatus> {
        let c = &self.conn;
        let built: Option<String> =
            c.query_row("SELECT value FROM link_meta WHERE key = 'built'", [], |r| r.get(0)).optional()?;
        let n = |t: &str| -> rusqlite::Result<i64> { c.query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get(0)) };
        Ok(LinkIndexStatus {
            built: built.as_deref() == Some("1"),
            dirty: n("link_dirty")?,
            links: n("links")?,
            urls: n("link_urls")?,
        })
    }

    /// Index the blocks that changed through a path that does not do it itself (history
    /// restore does; the v1 import does not). Returns how many were indexed.
    pub fn links_sync(&mut self) -> Result<usize> {
        self.require(Action::DerivedIndex)?;
        let tx = self.conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let n = process_dirty(&tx)?;
        tx.commit()?;
        Ok(n)
    }

    /// One slice of the full build: indexes the blocks with `seq` in `(after, after + chunk]`.
    /// Returns the cursor for the next call, or `None` once everything is indexed (the index is
    /// then marked built). Each call is one short transaction, so a caller can interleave them
    /// with edits. Start with `after = 0`.
    pub fn links_build_step(&mut self, after: i64, chunk: i64) -> Result<Option<i64>> {
        self.require(Action::DerivedIndex)?;
        let tx = self.conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        process_dirty(&tx)?;
        let max: i64 = tx.query_row("SELECT COALESCE(MAX(seq), 0) FROM blocks", [], |r| r.get(0))?;
        let hi = after.saturating_add(chunk.max(1)).min(max);
        if hi > after {
            let seqs: Vec<i64> = {
                let mut st = tx.prepare_cached(&format!("SELECT seq FROM blocks WHERE seq > ?1 AND seq <= ?2 AND {NEEDS_LINKS}"))?;
                st.query_map([after, hi], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
            };
            for s in seqs {
                reindex_block(&tx, s)?;
            }
        }
        let next = (hi < max).then_some(hi);
        if next.is_none() {
            set_meta(&tx, "built", "1")?;
        }
        tx.commit()?;
        Ok(next)
    }

    /// Throw the index away and build it again in slices of `chunk` block rows.
    pub fn rebuild_link_index(&mut self, chunk: i64) -> Result<LinkBuildReport> {
        self.require(Action::DerivedIndex)?;
        {
            let tx = self.conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            tx.execute_batch("DELETE FROM links; DELETE FROM link_urls; DELETE FROM link_dirty;")?;
            set_meta(&tx, "built", "0")?;
            tx.commit()?;
        }
        let mut cur = 0;
        while let Some(next) = self.links_build_step(cur, chunk)? {
            cur = next;
        }
        let c = &self.conn;
        let one = |sql: &str| -> rusqlite::Result<i64> { c.query_row(sql, [], |r| r.get(0)) };
        Ok(LinkBuildReport {
            blocks_scanned: one("SELECT COUNT(*) FROM blocks")?,
            blocks_with_links: one("SELECT COUNT(DISTINCT block_seq) FROM (SELECT block_seq FROM links UNION ALL SELECT block_seq FROM link_urls)")?,
            links: one("SELECT COUNT(*) FROM links")?,
            urls: one("SELECT COUNT(*) FROM link_urls")?,
        })
    }

    // ---------------------------------------------------------------- queries

    /// Links into `page`, grouped by source page (live sources first, then trashed ones, each by
    /// title), at most `limit` links in total. A page's own links to itself are left out.
    pub fn backlinks(&self, page_id: &str, limit: usize) -> Result<Vec<BacklinkGroup>> {
        let mut st = self.conn.prepare_cached(
            "SELECT b.page_id, p.title, p.emoji, p.trashed_at IS NOT NULL, b.id, l.kind, l.snippet
             FROM links l JOIN blocks b ON b.seq = l.block_seq JOIN pages p ON p.id = b.page_id
             WHERE l.target = ?1 AND b.page_id <> ?1
             ORDER BY p.trashed_at IS NOT NULL, p.title COLLATE NOCASE, b.page_id, b.ord
             LIMIT ?2",
        )?;
        let mut q = st.query(params![page_id, limit as i64])?;
        let mut out: Vec<BacklinkGroup> = Vec::new();
        while let Some(r) = q.next()? {
            let pid: String = r.get(0)?;
            let link = BacklinkRef { block_id: r.get(4)?, kind: LinkKind::from_code(r.get(5)?), snippet: r.get(6)? };
            match out.last_mut() {
                Some(g) if g.page_id == pid => g.links.push(link),
                _ => out.push(BacklinkGroup {
                    page_id: pid,
                    title: r.get(1)?,
                    emoji: r.get(2)?,
                    trashed: r.get::<_, i64>(3)? != 0,
                    links: vec![link],
                }),
            }
        }
        Ok(out)
    }

    /// Number of live pages that link to `page_id` (the badge of the tab).
    pub fn backlink_page_count(&self, page_id: &str) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(DISTINCT b.page_id) FROM links l JOIN blocks b ON b.seq = l.block_seq
             JOIN pages p ON p.id = b.page_id
             WHERE l.target = ?1 AND b.page_id <> ?1 AND p.trashed_at IS NULL",
            [page_id],
            |r| r.get(0),
        )?)
    }

    /// Links out of `page_id` in block order, with the state of each target. Self links are left out.
    pub fn outgoing(&self, page_id: &str) -> Result<Vec<OutgoingLink>> {
        let mut st = self.conn.prepare_cached(
            "SELECT l.target, t.title, t.emoji, t.trashed_at IS NOT NULL, t.id IS NULL, b.id, l.kind, l.snippet
             FROM blocks b JOIN links l ON l.block_seq = b.seq LEFT JOIN pages t ON t.id = l.target
             WHERE b.page_id = ?1 AND l.target <> ?1 ORDER BY b.ord, l.target",
        )?;
        let v = st
            .query_map([page_id], |r| {
                let missing: i64 = r.get(4)?;
                let trashed: i64 = r.get(3)?;
                Ok(OutgoingLink {
                    target: r.get(0)?,
                    title: r.get(1)?,
                    emoji: r.get(2)?,
                    state: if missing != 0 {
                        TargetState::Missing
                    } else if trashed != 0 {
                        TargetState::Trashed
                    } else {
                        TargetState::Live
                    },
                    block_id: r.get(5)?,
                    kind: LinkKind::from_code(r.get(6)?),
                    snippet: r.get(7)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Links whose target page does not exist or is in the trash, from live pages: of one
    /// page, or of the whole notebook (`None`), at most `limit`.
    pub fn broken_links(&self, page_id: Option<&str>, limit: usize) -> Result<Vec<BrokenLink>> {
        // Two statements: with a page the scan is driven by its blocks (index), without it by the links.
        let sql = if page_id.is_some() {
            "SELECT b.page_id, p.title, b.id, l.target, t.id IS NULL, l.kind, l.snippet
             FROM blocks b JOIN links l ON l.block_seq = b.seq JOIN pages p ON p.id = b.page_id
             LEFT JOIN pages t ON t.id = l.target
             WHERE b.page_id = ?1 AND p.trashed_at IS NULL AND (t.id IS NULL OR t.trashed_at IS NOT NULL)
               AND l.target <> b.page_id
             ORDER BY b.ord LIMIT ?2"
        } else {
            "SELECT b.page_id, p.title, b.id, l.target, t.id IS NULL, l.kind, l.snippet
             FROM links l JOIN blocks b ON b.seq = l.block_seq JOIN pages p ON p.id = b.page_id
             LEFT JOIN pages t ON t.id = l.target
             WHERE p.trashed_at IS NULL AND (t.id IS NULL OR t.trashed_at IS NOT NULL)
               AND l.target <> b.page_id AND ?1 IS NULL
             ORDER BY p.title COLLATE NOCASE, b.page_id, b.ord LIMIT ?2"
        };
        let mut st = self.conn.prepare_cached(sql)?;
        let v = st
            .query_map(params![page_id, limit as i64], |r| {
                let missing: i64 = r.get(4)?;
                Ok(BrokenLink {
                    source_page: r.get(0)?,
                    source_title: r.get(1)?,
                    block_id: r.get(2)?,
                    target: r.get(3)?,
                    state: if missing != 0 { TargetState::Missing } else { TargetState::Trashed },
                    kind: LinkKind::from_code(r.get(5)?),
                    snippet: r.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// External URLs of a page, in block order.
    pub fn external_urls(&self, page_id: &str) -> Result<Vec<ExternalUrl>> {
        let mut st = self.conn.prepare_cached(
            "SELECT b.id, u.url FROM blocks b JOIN link_urls u ON u.block_seq = b.seq
             WHERE b.page_id = ?1 ORDER BY b.ord, u.url",
        )?;
        let v = st
            .query_map([page_id], |r| Ok(ExternalUrl { block_id: r.get(0)?, url: r.get(1)? }))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Blocks of other live pages whose text contains the title of `page_id` without linking to
    /// it (full-text search, case and accent blind for the candidates, then an exact
    /// case-insensitive check on the readable text). At most `limit`.
    pub fn unlinked_mentions(&self, page_id: &str, limit: usize) -> Result<Vec<UnlinkedMention>> {
        let title: Option<String> =
            self.conn.query_row("SELECT title FROM pages WHERE id = ?1", [page_id], |r| r.get(0)).optional()?;
        let title = title.map(|t| t.trim().to_string()).unwrap_or_default();
        if title.chars().count() < 2 || limit == 0 {
            return Ok(Vec::new());
        }
        let Some(m) = fts_query(&format!("\"{}\"", title.replace('"', ""))) else { return Ok(Vec::new()) };
        let needle: Vec<char> = title.chars().flat_map(char::to_lowercase).collect();
        let mut st = self.conn.prepare_cached(
            "SELECT b.page_id, p.title, p.emoji, b.id, b.text, b.kind
             FROM blocks_fts f JOIN blocks b ON b.seq = f.rowid JOIN pages p ON p.id = b.page_id
             WHERE blocks_fts MATCH ?1 AND p.trashed_at IS NULL AND b.page_id <> ?2 AND b.kind <> 'child_page'
               AND NOT EXISTS (SELECT 1 FROM links l WHERE l.block_seq = b.seq AND l.target = ?2)
             LIMIT ?3",
        )?;
        let mut q = st.query(params![m, page_id, (limit * 6 + 20) as i64])?;
        let mut out = Vec::new();
        while let Some(r) = q.next()? {
            let text: String = r.get(4)?;
            let kind: String = r.get(5)?;
            // Only what a reader sees counts: the cards of a canvas, the cells of a table, not their JSON.
            let plain = scan(&readable_text(&kind, &text)).plain;
            let lower: Vec<char> = plain.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
            let Some(pos) = find_sub(&lower, &needle) else { continue };
            out.push(UnlinkedMention {
                page_id: r.get(0)?,
                title: r.get(1)?,
                emoji: r.get(2)?,
                block_id: r.get(3)?,
                snippet: snippet_around(&plain, pos),
                linkable: is_inline_text(&kind),
            });
            if out.len() >= limit {
                break;
            }
        }
        Ok(out)
    }

    /// The link graph of the notebook: live pages as nodes, one edge per ordered pair of live
    /// pages with at least one link (self links left out). `include_orphans = false` keeps only
    /// pages with at least one edge. The page hierarchy is in `GraphNode::parent_id`.
    pub fn graph(&self, include_orphans: bool) -> Result<Graph> {
        let edges = self.all_edges()?;
        let mut degree: HashMap<&str, (u32, u32)> = HashMap::new();
        for e in &edges {
            degree.entry(e.from.as_str()).or_default().0 += 1;
            degree.entry(e.to.as_str()).or_default().1 += 1;
        }
        let mut st = self.conn.prepare_cached(
            "SELECT id, title, emoji, parent_id FROM pages WHERE trashed_at IS NULL ORDER BY sort_key, id",
        )?;
        let mut nodes = Vec::new();
        let mut q = st.query([])?;
        while let Some(r) = q.next()? {
            let id: String = r.get(0)?;
            let (o, i) = degree.get(id.as_str()).copied().unwrap_or((0, 0));
            if !include_orphans && o + i == 0 {
                continue;
            }
            let parent: Option<String> = r.get(3)?;
            nodes.push(GraphNode {
                title: r.get(1)?,
                emoji: r.get(2)?,
                parent_id: parent.filter(|p| !p.is_empty()),
                out_links: o,
                in_links: i,
                id,
            });
        }
        Ok(Graph { nodes, edges })
    }

    fn all_edges(&self) -> Result<Vec<GraphEdge>> {
        let mut st = self.conn.prepare_cached(
            "SELECT b.page_id, l.target, COUNT(*)
             FROM links l JOIN blocks b ON b.seq = l.block_seq
             JOIN pages ps ON ps.id = b.page_id JOIN pages pt ON pt.id = l.target
             WHERE ps.trashed_at IS NULL AND pt.trashed_at IS NULL AND b.page_id <> l.target
             GROUP BY b.page_id, l.target ORDER BY b.page_id, l.target",
        )?;
        let v = st
            .query_map([], |r| Ok(GraphEdge { from: r.get(0)?, to: r.get(1)?, weight: r.get::<_, i64>(2)? as u32 }))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// The pages within `depth` link steps of `page_id` (either direction), the centre first,
    /// at most `max_nodes` pages, and every edge between them. For a local graph.
    pub fn neighbourhood(&self, page_id: &str, depth: u32, max_nodes: usize) -> Result<Graph> {
        let live: Option<(String, Option<String>, Option<String>)> = self
            .conn
            .query_row("SELECT title, emoji, parent_id FROM pages WHERE id = ?1 AND trashed_at IS NULL", [page_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .optional()?;
        if live.is_none() {
            return Ok(Graph::default());
        }
        let mut inc = self.conn.prepare_cached(
            "SELECT DISTINCT b.page_id FROM links l JOIN blocks b ON b.seq = l.block_seq
             JOIN pages p ON p.id = b.page_id WHERE l.target = ?1 AND p.trashed_at IS NULL AND b.page_id <> ?1",
        )?;
        let mut out = self.conn.prepare_cached(
            "SELECT DISTINCT l.target FROM blocks b JOIN links l ON l.block_seq = b.seq
             JOIN pages p ON p.id = l.target WHERE b.page_id = ?1 AND p.trashed_at IS NULL AND l.target <> ?1",
        )?;
        let mut order: Vec<String> = vec![page_id.to_string()];
        let mut seen: HashSet<String> = HashSet::from([page_id.to_string()]);
        let mut queue: VecDeque<(String, u32)> = VecDeque::from([(page_id.to_string(), 0)]);
        'bfs: while let Some((p, d)) = queue.pop_front() {
            if d >= depth {
                continue;
            }
            let mut next: Vec<String> = out.query_map([&p], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            next.extend(inc.query_map([&p], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?);
            for n in next {
                if order.len() >= max_nodes.max(1) {
                    break 'bfs;
                }
                if seen.insert(n.clone()) {
                    order.push(n.clone());
                    queue.push_back((n, d + 1));
                }
            }
        }
        // edges among the chosen pages
        let mut edges: Vec<GraphEdge> = Vec::new();
        {
            let mut st = self.conn.prepare_cached(
                "SELECT l.target, COUNT(*) FROM blocks b JOIN links l ON l.block_seq = b.seq
                 WHERE b.page_id = ?1 AND l.target <> ?1 GROUP BY l.target",
            )?;
            for p in &order {
                let rows: Vec<(String, i64)> =
                    st.query_map([p], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
                for (to, w) in rows {
                    if seen.contains(&to) {
                        edges.push(GraphEdge { from: p.clone(), to, weight: w as u32 });
                    }
                }
            }
        }
        let mut degree: HashMap<&str, (u32, u32)> = HashMap::new();
        for e in &edges {
            degree.entry(e.from.as_str()).or_default().0 += 1;
            degree.entry(e.to.as_str()).or_default().1 += 1;
        }
        let mut nodes = Vec::with_capacity(order.len());
        let mut meta = self.conn.prepare_cached("SELECT title, emoji, parent_id FROM pages WHERE id = ?1")?;
        for id in &order {
            let (title, emoji, parent): (String, Option<String>, Option<String>) =
                meta.query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            let (o, i) = degree.get(id.as_str()).copied().unwrap_or((0, 0));
            nodes.push(GraphNode {
                id: id.clone(),
                title,
                emoji,
                parent_id: parent.filter(|p| !p.is_empty()),
                out_links: o,
                in_links: i,
            });
        }
        Ok(Graph { nodes, edges })
    }
}

/// Char ranges of `chars` that are already a link (a `[label](dest)` or a bare URL).
fn link_spans(chars: &[char]) -> Vec<(usize, usize)> {
    let n = chars.len();
    let mut spans = Vec::new();
    let mut i = 0;
    while i < n {
        match chars[i] {
            '[' => match find_link(chars, i) {
                Some((_, _, _, after)) => {
                    spans.push((i, after));
                    i = after;
                }
                None => i += 1,
            },
            'f' | 'h' | 'H' if (i == 0 || !chars[i - 1].is_alphanumeric()) && (starts_with_at(chars, i, "folio://") || is_http_at(chars, i)) => {
                let mut j = i;
                while j < n && !chars[j].is_whitespace() && !matches!(chars[j], ')' | '"' | '<' | '>' | ']') {
                    j += 1;
                }
                spans.push((i, j));
                i = j.max(i + 1);
            }
            _ => i += 1,
        }
    }
    spans
}

impl Store {
    /// Make the first plain occurrence of the title of `target_page` in block `block_id` a link
    /// (`[typed text](folio://open/<id>)`), keeping the text as the author typed it. This is the
    /// "Enlazar" action of an unlinked mention. Returns false when the block, the page or a free
    /// occurrence is not there (nothing is written then). The change goes through
    /// [`Store::update_block_text`], so it is logged, indexed and searchable like any edit.
    pub fn link_unlinked_mention(&mut self, block_id: &str, target_page: &str) -> Result<bool> {
        self.require(Action::Edit)?;
        let Some((page, _)) = self.find_block(block_id)? else { return Ok(false) };
        let title: Option<String> =
            self.conn.query_row("SELECT title FROM pages WHERE id = ?1", [target_page], |r| r.get(0)).optional()?;
        let Some(title) = title.map(|t| t.trim().to_string()).filter(|t| t.chars().count() >= 2) else { return Ok(false) };
        let (kind, text): (String, String) = self
            .conn
            .query_row("SELECT kind, text FROM blocks WHERE id = ?1", [block_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        if !is_inline_text(&kind) || page == target_page {
            return Ok(false);
        }
        let chars: Vec<char> = text.chars().collect();
        let low = |c: char| c.to_lowercase().next().unwrap_or(c);
        let lower: Vec<char> = chars.iter().map(|&c| low(c)).collect();
        let needle: Vec<char> = title.chars().map(low).collect();
        let spans = link_spans(&chars);
        let mut from = 0;
        let pos = loop {
            let Some(rel) = find_sub(&lower[from..], &needle) else { return Ok(false) };
            let p = from + rel;
            let end = p + needle.len();
            if !spans.iter().any(|&(a, b)| p < b && end > a) {
                break p;
            }
            from = p + 1;
        };
        let typed: String = chars[pos..pos + needle.len()].iter().collect();
        if typed.contains(['[', ']']) {
            return Ok(false);
        }
        let mut out: String = chars[..pos].iter().collect();
        out.push_str(&format!("[{typed}]({})", folio_page_uri(target_page)));
        out.extend(&chars[pos + needle.len()..]);
        self.update_block_text(&page, block_id, &out)
    }
}

/// Kinds whose text is inline Markdown. The others keep JSON (canvas, database, table, page embed…) or
/// something else that is not prose.
fn is_inline_text(kind: &str) -> bool {
    matches!(
        kind,
        "paragraph" | "text" | "h1" | "h2" | "h3" | "bullet" | "bulleted" | "numbered" | "todo" | "checkbox" | "toggle" | "quote" | "callout" | "task"
    )
}

/// The text of a block as a reader sees it: inline text as it is; a block kept as JSON (a canvas, a
/// database, a table…), the strings people wrote in it (card texts, cell values, names), joined.
fn readable_text(kind: &str, text: &str) -> String {
    // `any`: inside cell values (a database row's `values`, a table's `cells`), whatever their keys.
    fn walk(v: &serde_json::Value, key: Option<&str>, any: bool, out: &mut Vec<String>) {
        use serde_json::Value;
        match v {
            Value::String(s) if any || key.is_none_or(|k| matches!(k, "text" | "title" | "name" | "label" | "content" | "value" | "caption")) => {
                if !s.trim().is_empty() {
                    out.push(s.trim().to_string());
                }
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, None, any, out)),
            Value::Object(m) => m.iter().for_each(|(k, x)| walk(x, Some(k), any || matches!(k.as_str(), "values" | "cells"), out)),
            _ => {}
        }
    }
    if is_inline_text(kind) {
        return text.to_string();
    }
    match serde_json::from_str::<serde_json::Value>(text) {
        Ok(v @ (serde_json::Value::Object(_) | serde_json::Value::Array(_))) => {
            let mut parts = Vec::new();
            walk(&v, Some(""), false, &mut parts);
            parts.join(" · ")
        }
        _ => text.to_string(),
    }
}

fn find_sub(hay: &[char], needle: &[char]) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    (0..=hay.len() - needle.len()).find(|&i| hay[i..i + needle.len()] == *needle)
}

// ----------------------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::Block;
    use serde_json::json;

    const ID: &str = "0b8e6c1e-1111-4222-8333-444455556666";
    const ID2: &str = "7f7f7f7f-aaaa-4bbb-8ccc-ddddeeeeffff";

    fn pages(text: &str) -> Vec<(String, LinkKind)> {
        extract_links("paragraph", text, None).pages.into_iter().map(|l| (l.target, l.kind)).collect()
    }

    #[test]
    fn uri_forms() {
        assert_eq!(parse_folio_uri(&format!("folio://open/{ID}")), Some(ID.into()));
        assert_eq!(parse_folio_uri(&format!("  FOLIO://OPEN/{ID}  ")), Some(ID.into()));
        assert_eq!(parse_folio_uri("folio://open/a%20b%2Fc"), Some("a b/c".into()));
        assert_eq!(parse_folio_uri("folio://open/id?x=1#frag"), Some("id".into()));
        assert_eq!(parse_folio_uri("folio://open/"), None);
        assert_eq!(parse_folio_uri("folio://open/a/b"), None);
        assert_eq!(parse_folio_uri("folio://oauth/notion/callback"), None);
        assert_eq!(parse_folio_uri("https://open/x"), None);
        assert_eq!(parse_folio_uri("folio://open/é"), Some("é".into()));
        // encode / decode round trip
        for id in [ID, "a b", "ñandú/x", "100%"] {
            assert_eq!(parse_folio_uri(&folio_page_uri(id)).as_deref(), Some(id), "{id}");
        }
        assert_eq!(folio_page_uri("a b"), "folio://open/a%20b");
    }

    #[test]
    fn inline_mention_and_markdown_link() {
        let t = format!("Ver [@Mi página](folio://open/{ID}) y [otra cosa](folio://open/{ID2}) hoy");
        let l = extract_links("paragraph", &t, None);
        assert_eq!(l.pages.len(), 2);
        assert_eq!((l.pages[0].target.as_str(), l.pages[0].kind), (ID, LinkKind::Mention));
        assert_eq!((l.pages[1].target.as_str(), l.pages[1].kind), (ID2, LinkKind::Link));
        assert_eq!(l.pages[0].snippet, "Ver @Mi página y otra cosa hoy");
        assert!(l.urls.is_empty());
    }

    #[test]
    fn bare_uri_and_trailing_punctuation() {
        assert_eq!(pages(&format!("mira folio://open/{ID}.")), vec![(ID.to_string(), LinkKind::Link)]);
        assert_eq!(pages(&format!("(folio://open/{ID})")), vec![(ID.to_string(), LinkKind::Link)]);
        assert_eq!(pages(&format!("\"folio://open/{ID}\"")), vec![(ID.to_string(), LinkKind::Link)]);
        assert!(pages("folio://import?session=1").is_empty());
    }

    #[test]
    fn mention_at_the_start_of_a_block_the_way_the_picker_writes_it() {
        // `cmd_mention_page` replaces the whole block text with the link, no trailing space
        let t = format!("[@Título](folio://open/{ID})");
        let l = extract_links("paragraph", &t, None);
        assert_eq!(l.pages, vec![PageLink { target: ID.into(), kind: LinkKind::Mention, snippet: "@Título".into() }]);
    }

    #[test]
    fn same_target_twice_is_one_link() {
        let t = format!("[a](folio://open/{ID}) and [b](folio://open/{ID})");
        assert_eq!(extract_links("paragraph", &t, None).pages.len(), 1);
    }

    #[test]
    fn page_embed_block_links_to_its_page() {
        let l = extract_links("pageEmbed", &format!(r#"{{"pageId":"{ID}","heading":"Plan"}}"#), None);
        assert_eq!(l.pages, vec![PageLink { target: ID.into(), kind: LinkKind::Link, snippet: tr!("store-link-embedded-page") }]);
        assert!(extract_links("pageEmbed", r#"{"missing":"Nota"}"#, None).pages.is_empty());
        assert!(extract_links("pageEmbed", "", None).pages.is_empty());
    }

    #[test]
    fn embeds_are_indexed_on_insert_and_in_old_notebooks() {
        let (_d, mut s) = open();
        let a = s.create_page(None, "A").unwrap();
        let b = s.create_page(None, "B").unwrap();
        add(&mut s, &b.id, "e1", "pageEmbed", &format!(r#"{{"pageId":"{}"}}"#, a.id));
        assert_eq!(s.backlinks(&a.id, 100).unwrap()[0].page_id, b.id);
        // A notebook whose triggers predate embeds: they are made again and its embeds indexed.
        s.conn.execute_batch("DROP TRIGGER links_ai; DROP TRIGGER links_au; DELETE FROM links;").unwrap();
        s.conn
            .execute_batch(&LINKS_SCHEMA.replace("IN ('child_page', 'pageEmbed')", "= 'child_page'").replace("new.kind = 'child_page' OR old.kind = 'child_page'", "new.kind = 'child_page'"))
            .unwrap();
        assert!(s.backlinks(&a.id, 100).unwrap().is_empty());
        ensure_links_schema(&s.conn).unwrap();
        assert_eq!(s.backlinks(&a.id, 100).unwrap()[0].page_id, b.id);
    }

    #[test]
    fn child_page_block() {
        let l = extract_links("child_page", &format!(" {ID}\n"), None);
        assert_eq!(l.pages, vec![PageLink { target: ID.into(), kind: LinkKind::Child, snippet: String::new() }]);
        assert!(extract_links("child_page", "", None).pages.is_empty());
        assert!(extract_links("child_page", "two words", None).pages.is_empty());
    }

    #[test]
    fn external_urls_are_kept_apart() {
        let t = "[Rust](https://www.rust-lang.org/learn) and https://example.com/a?b=1, plus http://x.org.";
        let l = extract_links("paragraph", t, None);
        assert!(l.pages.is_empty());
        assert_eq!(l.urls, vec!["https://www.rust-lang.org/learn", "https://example.com/a?b=1", "http://x.org"]);
        // a bookmark: the url lives in `extra`
        let l = extract_links("bookmark", "Articulo", Some(r#"{"url":"https://example.com/articles/9","color":"x"}"#));
        assert_eq!(l.urls, vec!["https://example.com/articles/9"]);
        // an attachment path is neither
        let l = extract_links("file", "doc", Some(r#"{"url":"attachments/file-001.pdf"}"#));
        assert!(l.urls.is_empty() && l.pages.is_empty());
        // a bookmark pointing at a page
        let l = extract_links("bookmark", "x", Some(&json!({"url": folio_page_uri(ID)}).to_string()));
        assert_eq!(l.pages.len(), 1);
    }

    #[test]
    fn images_and_broken_syntax_are_not_links() {
        assert!(extract_links("paragraph", "![alt](https://example.com/a.png)", None).urls.is_empty());
        assert!(pages("[roto](folio://open/").is_empty());
        assert!(pages("[texto vacío]()").is_empty());
        assert!(pages(r"\[x\](folio://open/zzz)").len() <= 1); // escaped brackets: only the bare URI may count
        assert_eq!(extract_links("paragraph", "[a](<https://example.com/x y>)", None).urls, vec!["https://example.com/x y"]);
        assert_eq!(extract_links("paragraph", "[t](https://e.com \"title\")", None).urls, vec!["https://e.com"]);
        assert!(extract_links("paragraph", "nohttp://x or xhttps://y", None).urls.is_empty());
    }

    #[test]
    fn long_blocks_get_a_window_around_the_link() {
        let filler = "palabra ".repeat(60);
        let t = format!("{filler}[@X](folio://open/{ID}) {filler}");
        let s = extract_links("paragraph", &t, None).pages.remove(0).snippet;
        assert!(s.starts_with('…') && s.ends_with('…'), "{s}");
        assert!(s.contains("@X"));
        assert!(s.chars().count() <= SNIPPET_CHARS + 2);
    }

    // ---- store

    fn blk(id: &str, kind: &str, text: &str) -> Block {
        serde_json::from_value(json!({"id": id, "type": kind, "text": text})).unwrap()
    }

    fn open() -> (tempfile::TempDir, Store) {
        let d = tempfile::tempdir().unwrap();
        let s = Store::create(d.path().join("n.db"), Default::default()).unwrap();
        (d, s)
    }

    fn add(s: &mut Store, page: &str, id: &str, kind: &str, text: &str) {
        s.insert_block(page, None, None, &blk(id, kind, text)).unwrap();
    }

    #[test]
    fn index_follows_edits_inside_the_same_transaction() {
        let (_d, mut s) = open();
        let a = s.create_page(None, "Alpha").unwrap();
        let b = s.create_page(None, "Beta").unwrap();
        let c = s.create_page(None, "Gamma").unwrap();
        add(&mut s, &b.id, "b1", "paragraph", &format!("hello [@Alpha]({}) there", folio_page_uri(&a.id)));
        add(&mut s, &c.id, "c1", "paragraph", &format!("plain, then {}", folio_page_uri(&a.id)));
        add(&mut s, &c.id, "c2", "child_page", &a.id);
        add(&mut s, &c.id, "c3", "bookmark", "x");

        let g = s.backlinks(&a.id, 100).unwrap();
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].title, "Beta");
        assert_eq!(g[0].links[0].block_id, "b1");
        assert_eq!(g[0].links[0].kind, LinkKind::Mention);
        assert_eq!(g[0].links[0].snippet, "hello @Alpha there");
        assert_eq!(g[1].title, "Gamma");
        assert_eq!(g[1].links.len(), 2);
        assert_eq!(s.backlink_page_count(&a.id).unwrap(), 2);
        assert_eq!(s.link_index_status().unwrap().dirty, 0);

        // edit: remove the link; add another
        s.update_block_text(&b.id, "b1", "no link now").unwrap();
        assert_eq!(s.backlinks(&a.id, 100).unwrap().len(), 1);
        s.update_block_text(&b.id, "b1", &format!("see [{}]({})", "Gamma", folio_page_uri(&c.id))).unwrap();
        assert_eq!(s.backlinks(&c.id, 100).unwrap()[0].page_id, b.id);
        // fields patch: kind change to child_page
        let p = crate::BlockPatch { text: Some(a.id.clone()), kind: Some("child_page".into()), ..Default::default() };
        s.update_block_fields(&b.id, "b1", &p).unwrap();
        assert_eq!(s.backlinks(&a.id, 100).unwrap().iter().find(|g| g.page_id == b.id).unwrap().links[0].kind, LinkKind::Child);
        // delete
        s.delete_block(&b.id, "b1").unwrap();
        assert!(s.backlinks(&c.id, 100).unwrap().is_empty());
        assert!(s.backlinks(&a.id, 100).unwrap().iter().all(|g| g.page_id != b.id));
        // outgoing of Gamma
        let o = s.outgoing(&c.id).unwrap();
        assert_eq!(o.len(), 2);
        assert!(o.iter().all(|l| l.target == a.id && l.state == TargetState::Live && l.title.as_deref() == Some("Alpha")));
    }

    #[test]
    fn rename_needs_no_rewrite_and_trash_shows_muted_then_restores() {
        let (_d, mut s) = open();
        let a = s.create_page(None, "Alpha").unwrap();
        let b = s.create_page(None, "Beta").unwrap();
        add(&mut s, &b.id, "b1", "paragraph", &format!("[@Alpha]({})", folio_page_uri(&a.id)));
        s.rename_page(&a.id, "Alpha renamed").unwrap();
        assert_eq!(s.outgoing(&b.id).unwrap()[0].title.as_deref(), Some("Alpha renamed"));
        // the source goes to the trash: still listed, flagged
        s.trash_page(&b.id).unwrap();
        let g = s.backlinks(&a.id, 10).unwrap();
        assert_eq!(g.len(), 1);
        assert!(g[0].trashed);
        assert_eq!(s.backlink_page_count(&a.id).unwrap(), 0);
        // back from the trash; then the target goes: Beta's link is broken
        s.restore_trashed_page(&b.id).unwrap();
        s.trash_page(&a.id).unwrap();
        let br = s.broken_links(None, 10).unwrap();
        assert_eq!(br.len(), 1);
        assert_eq!(br[0].state, TargetState::Trashed);
        assert_eq!(s.outgoing(&b.id).unwrap()[0].state, TargetState::Trashed);
    }

    #[test]
    fn broken_links_missing_and_trashed() {
        let (_d, mut s) = open();
        let a = s.create_page(None, "Alpha").unwrap();
        let b = s.create_page(None, "Beta").unwrap();
        add(&mut s, &a.id, "a1", "paragraph", &format!("[x]({}) and [y]({})", folio_page_uri("nowhere"), folio_page_uri(&b.id)));
        assert!(s.broken_links(None, 10).unwrap().len() == 1);
        s.trash_page(&b.id).unwrap();
        let br = s.broken_links(Some(&a.id), 10).unwrap();
        assert_eq!(br.len(), 2);
        assert!(br.iter().any(|l| l.state == TargetState::Missing && l.target == "nowhere"));
        assert!(br.iter().any(|l| l.state == TargetState::Trashed && l.target == b.id));
        assert!(s.broken_links(Some(&b.id), 10).unwrap().is_empty());
    }

    #[test]
    fn full_build_for_a_notebook_without_an_index_and_dirty_leftovers() {
        let (_d, mut s) = open();
        let a = s.create_page(None, "Alpha").unwrap();
        let b = s.create_page(None, "Beta").unwrap();
        for i in 0..50 {
            add(&mut s, &b.id, &format!("p{i}"), "paragraph", &format!("n{i} [@Alpha]({}) https://example.com/{i}", folio_page_uri(&a.id)));
        }
        // simulate a notebook that never had an index
        s.conn.execute_batch("DELETE FROM links; DELETE FROM link_urls; DELETE FROM link_dirty; DELETE FROM link_meta;").unwrap();
        assert!(s.backlinks(&a.id, 10).unwrap().is_empty());
        let st = s.link_index_status().unwrap();
        assert!(!st.built);
        // the step API, in small slices
        let mut cur = 0;
        let mut steps = 0;
        while let Some(n) = s.links_build_step(cur, 7).unwrap() {
            cur = n;
            steps += 1;
        }
        assert!(steps > 3);
        let st = s.link_index_status().unwrap();
        assert!(st.built);
        assert_eq!((st.links, st.urls), (50, 50));
        assert_eq!(s.backlinks(&a.id, 100).unwrap()[0].links.len(), 50);
        assert_eq!(s.external_urls(&b.id).unwrap().len(), 50);
        // a write that bypasses the hooks leaves dirty rows; links_sync picks them up
        s.conn.execute("UPDATE blocks SET text = 'cleared' WHERE id = 'p3'", []).unwrap();
        assert_eq!(s.link_index_status().unwrap().dirty, 1);
        assert_eq!(s.links_sync().unwrap(), 1);
        assert_eq!(s.link_index_status().unwrap(), LinkIndexStatus { built: true, dirty: 0, links: 49, urls: 49 });
        // full rebuild gives the same index
        let rep = s.rebuild_link_index(13).unwrap();
        assert_eq!((rep.links, rep.urls), (49, 49));
    }

    #[test]
    fn seq_reuse_after_deleting_the_last_block_leaves_no_stale_rows() {
        let (_d, mut s) = open();
        let a = s.create_page(None, "Alpha").unwrap();
        let b = s.create_page(None, "Beta").unwrap();
        add(&mut s, &b.id, "last", "paragraph", &format!("[x]({})", folio_page_uri(&a.id)));
        s.delete_block(&b.id, "last").unwrap();
        add(&mut s, &b.id, "new", "paragraph", "innocent");
        assert!(s.backlinks(&a.id, 10).unwrap().is_empty());
        assert_eq!(s.link_index_status().unwrap().links, 0);
    }

    #[test]
    fn unlinked_mentions_exclude_linked_blocks_self_and_trash() {
        let (_d, mut s) = open();
        let a = s.create_page(None, "Proyecto Zeta").unwrap();
        let b = s.create_page(None, "Beta").unwrap();
        let c = s.create_page(None, "Gamma").unwrap();
        let t = s.create_page(None, "Trashed").unwrap();
        add(&mut s, &b.id, "b1", "paragraph", "Hoy avancé el proyecto zeta bastante");
        add(&mut s, &b.id, "b2", "paragraph", &format!("El [Proyecto Zeta]({}) ya enlazado", folio_page_uri(&a.id)));
        add(&mut s, &c.id, "c1", "paragraph", "PROYECTO ZETA en mayúsculas");
        add(&mut s, &a.id, "a1", "paragraph", "Proyecto Zeta en su propia página");
        add(&mut s, &t.id, "t1", "paragraph", "Proyecto Zeta en una página en la papelera");
        s.trash_page(&t.id).unwrap();
        let m = s.unlinked_mentions(&a.id, 20).unwrap();
        let ids: Vec<&str> = m.iter().map(|x| x.block_id.as_str()).collect();
        assert_eq!(ids.len(), 2, "{m:?}");
        assert!(ids.contains(&"b1") && ids.contains(&"c1"));
        assert!(m.iter().find(|x| x.block_id == "b1").unwrap().snippet.contains("proyecto zeta"));
        assert_eq!(s.unlinked_mentions(&a.id, 1).unwrap().len(), 1);
        // A canvas: its card's text, not its JSON, and no «Enlazar» (it would write into the JSON).
        let canvas = r#"{"nodes":[{"id":"n1","x":0.0,"y":0.0,"width":560.0,"text":"Ideas del proyecto zeta"}]}"#;
        add(&mut s, &c.id, "c2", "canvas", canvas);
        let m = s.unlinked_mentions(&a.id, 20).unwrap();
        let cv = m.iter().find(|x| x.block_id == "c2").expect("canvas mention");
        assert_eq!(cv.snippet, "Ideas del proyecto zeta");
        assert!(!cv.linkable && m.iter().find(|x| x.block_id == "c1").unwrap().linkable);
        assert!(!s.link_unlinked_mention("c2", &a.id).unwrap());
        // A link in a database cell: the snippet is around the cell's text, not the JSON.
        let db = format!(r#"{{"properties":[{{"id":"p1","name":"Nombre"}}],"rows":[{{"id":"r_1","values":{{"p1":"[ver zeta]({})"}}}}]}}"#, folio_page_uri(&a.id));
        let l = extract_links("database", &db, None);
        assert_eq!(l.pages.len(), 1);
        assert!(l.pages[0].snippet.ends_with("ver zeta") && !l.pages[0].snippet.contains('{'), "{:?}", l.pages[0].snippet);
    }

    #[test]
    fn graph_and_neighbourhood() {
        let (_d, mut s) = open();
        let p: Vec<_> = (0..6).map(|i| s.create_page(None, &format!("P{i}")).unwrap()).collect();
        let link = |to: usize| format!("[x]({})", folio_page_uri(&p[to].id));
        // 0 -> 1 -> 2 -> 3, 1 <- 4, 5 alone; 2 -> 2 (self)
        add(&mut s, &p[0].id, "x0", "paragraph", &link(1));
        add(&mut s, &p[1].id, "x1", "paragraph", &link(2));
        add(&mut s, &p[2].id, "x2", "paragraph", &format!("{} {}", link(3), link(2)));
        add(&mut s, &p[4].id, "x4", "paragraph", &link(1));
        add(&mut s, &p[4].id, "x4b", "paragraph", &link(1));
        let g = s.graph(false).unwrap();
        assert_eq!(g.nodes.len(), 5);
        assert_eq!(g.edges.len(), 4);
        let n1 = g.nodes.iter().find(|n| n.id == p[1].id).unwrap();
        assert_eq!((n1.in_links, n1.out_links), (2, 1));
        assert_eq!(g.edges.iter().find(|e| e.from == p[4].id).unwrap().weight, 2);
        assert_eq!(s.graph(true).unwrap().nodes.len(), 6);
        let near = s.neighbourhood(&p[1].id, 1, 50).unwrap();
        let ids: HashSet<&str> = near.nodes.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(near.nodes[0].id, p[1].id);
        assert_eq!(ids, [&p[0].id, &p[1].id, &p[2].id, &p[4].id].iter().map(|s| s.as_str()).collect());
        assert_eq!(near.edges.len(), 3);
        let near2 = s.neighbourhood(&p[1].id, 2, 50).unwrap();
        assert_eq!(near2.nodes.len(), 5);
        assert_eq!(s.neighbourhood(&p[1].id, 2, 3).unwrap().nodes.len(), 3);
        assert_eq!(s.neighbourhood(&p[5].id, 3, 50).unwrap().nodes.len(), 1);
        s.trash_page(&p[2].id).unwrap();
        assert_eq!(s.neighbourhood(&p[1].id, 3, 50).unwrap().nodes.len(), 3);
    }

    #[test]
    fn linking_an_unlinked_mention_rewrites_only_a_free_occurrence() {
        let (_d, mut s) = open();
        let a = s.create_page(None, "Proyecto Zeta").unwrap();
        let b = s.create_page(None, "Beta").unwrap();
        let other = s.create_page(None, "Otra").unwrap();
        let text = format!("[proyecto zeta]({}) y luego Proyecto Zeta de nuevo", folio_page_uri(&other.id));
        add(&mut s, &b.id, "b1", "paragraph", &text);
        assert!(s.link_unlinked_mention("b1", &a.id).unwrap());
        let now = s.load_blocks(&b.id).unwrap().into_iter().find(|x| x.id == "b1").unwrap().text;
        assert!(now.ends_with(&format!(" y luego [Proyecto Zeta]({}) de nuevo", folio_page_uri(&a.id))), "{now}");
        assert_eq!(s.backlinks(&a.id, 10).unwrap()[0].links[0].block_id, "b1");
        assert!(s.unlinked_mentions(&a.id, 10).unwrap().is_empty());
        // no free occurrence left, unknown block, own page
        assert!(!s.link_unlinked_mention("b1", &a.id).unwrap());
        assert!(!s.link_unlinked_mention("nope", &a.id).unwrap());
        add(&mut s, &a.id, "a1", "paragraph", "Proyecto Zeta aquí");
        assert!(!s.link_unlinked_mention("a1", &a.id).unwrap());
    }
}
