//! Page fields besides title and icon: description, cover, folder flag, typed
//! properties and tags. They live in the page's `extra` JSON with the same keys
//! and shapes as the previous Folio (`FolioPage.toJson`), so notebooks imported
//! from it show what they already had and export round-trips.
//!
//! Shapes:
//! - `description`: string (one paragraph under the title).
//! - `cover`: object `{"kind": "color", "value": "<preset id>"}` or
//!   `{"kind": "image", "value": "<attachment path or https URL>"}`, plus an optional
//!   `"offset"` (0..=100, vertical position of an image).
//! - `isFolder`: `true` (absent = page).
//! - `isSection`: `true` on a top-level page that is a section of the notebook (`sections.rs`).
//! - `properties`: array of `{"id", "name", "type", "value"?, "options"?, "visibility"?}`, `type` one of
//!   text, number, date (ms since epoch), select, status, url, checkbox (the previous Folio's) and
//!   multi_select (value: array of strings; Notion's multi-select). `visibility`: "always" (default,
//!   absent), "hideEmpty" or "hidden" — Notion's three choices; hidden is not deleted.
//! - `tags`: array of strings, trimmed, no duplicates.
//! - `fullWidth`: `true` (absent = normal width).
//! - `propsCollapsed`: `true` (absent = the properties section is open).
//! - `locked`: `true` (absent = editable): a locked page is read-only for every writer of the app.

use crate::roles::Action;
use anyhow::{Result, bail};
use folio_core::PageMeta;
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use serde_json::{Map, Value};

use crate::store::{Store, extra_from_sql, log_op};

/// The `extra` keys `set_page_field` accepts.
pub const PAGE_FIELDS: &[&str] = &["description", "cover", "isFolder", "isSection", "properties", "tags", "fullWidth", "propsCollapsed", "locked", "lastImportInfo", "rowOf"];

/// Property types of the previous Folio, in its order.
pub const PROPERTY_TYPES: &[&str] = &["text", "number", "date", "select", "status", "url", "checkbox", "multi_select"];

/// Visibility choices of a property (absent = "always").
pub const PROPERTY_VISIBILITY: &[&str] = &["always", "hideEmpty", "hidden"];

/// Default options of a new «Estado» property.
pub const DEFAULT_STATUS: &[&str] = &["Sin empezar", "En curso", "Hecho"];

/// [`DEFAULT_STATUS`] in the current language: use it to create a new «Estado» property.
pub fn default_status() -> Vec<String> {
    ["store-default-status-todo", "store-default-status-doing", "store-default-status-done"].iter().map(|id| folio_i18n::tr(id)).collect()
}

fn check(key: &str, v: &Value) -> Result<()> {
    let ok = match key {
        "description" => v.is_string(),
        "cover" => v.as_object().is_some_and(|o| {
            matches!(o.get("kind").and_then(Value::as_str), Some("color" | "image"))
                && o.get("value").is_some_and(Value::is_string)
        }),
        "isFolder" | "isSection" | "fullWidth" | "propsCollapsed" | "locked" => v.is_boolean(),
        "properties" => v.as_array().is_some_and(|a| {
            a.iter().all(|p| {
                p.get("id").is_some_and(Value::is_string)
                    && p.get("name").is_some_and(Value::is_string)
                    && p.get("type").and_then(Value::as_str).is_some_and(|t| PROPERTY_TYPES.contains(&t))
                    && p.get("visibility").is_none_or(|v| v.as_str().is_some_and(|v| PROPERTY_VISIBILITY.contains(&v)))
            })
        }),
        // Which app of this computer sent the page (as the previous Folio wrote it).
        "lastImportInfo" => v.is_object(),
        "rowOf" => ["db", "row"].iter().all(|k| v.get(*k).is_some_and(Value::is_string)),
        "tags" => v.as_array().is_some_and(|a| a.iter().all(Value::is_string)),
        _ => bail!("unknown page field `{key}`"),
    };
    if !ok {
        bail!("bad value for page field `{key}`");
    }
    Ok(())
}

/// Normalise what an empty value means: no description, no tags, `false` flags... are removed.
fn normalise(key: &str, v: Option<Value>) -> Option<Value> {
    match (key, v) {
        (_, None | Some(Value::Null)) => None,
        ("description", Some(Value::String(s))) => {
            let s = s.trim().to_string();
            (!s.is_empty()).then_some(Value::String(s))
        }
        ("isFolder" | "isSection" | "fullWidth" | "propsCollapsed" | "locked", Some(Value::Bool(false))) => None,
        ("tags", Some(Value::Array(a))) => {
            let mut seen = Vec::<String>::new();
            for t in a.into_iter().filter_map(|t| t.as_str().map(|s| s.trim().to_string())) {
                if !t.is_empty() && !seen.contains(&t) {
                    seen.push(t);
                }
            }
            (!seen.is_empty()).then(|| Value::Array(seen.into_iter().map(Value::String).collect()))
        }
        ("properties", Some(Value::Array(a))) if a.is_empty() => None,
        (_, v) => v,
    }
}

impl Store {
    /// A page's meta (also a trashed one), or `None` if it does not exist.
    pub fn page_meta(&self, page_id: &str) -> Result<Option<PageMeta>> {
        let row = self
            .conn
            .prepare_cached("SELECT title, emoji, parent_id, trashed_at, extra FROM pages WHERE id = ?1")?
            .query_row([page_id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                ))
            })
            .optional()?;
        let Some((title, emoji, parent_id, trashed, extra)) = row else { return Ok(None) };
        Ok(Some(PageMeta {
            id: page_id.to_string(),
            title,
            emoji,
            parent_id,
            trashed_at: trashed.and_then(|t| serde_json::from_str::<Value>(&t).ok()),
            extra: extra_from_sql(extra)?,
        }))
    }

    /// The page is locked (`locked: true`); a missing page counts as unlocked.
    pub fn page_locked(&self, page_id: &str) -> Result<bool> {
        Ok(self.page_meta(page_id)?.is_some_and(|m| m.extra.get("locked").and_then(Value::as_bool) == Some(true)))
    }

    /// Set (or with `None`, remove) one of `PAGE_FIELDS` in the page's meta. Empty values
    /// (blank description, no tags, `false`) remove the key. Returns false if the page does not
    /// exist; errors on an unknown key or a value of the wrong shape.
    pub fn set_page_field(&mut self, page_id: &str, key: &str, value: Option<Value>) -> Result<bool> {
        self.require(Action::Edit)?;
        if !PAGE_FIELDS.contains(&key) {
            bail!("unknown page field `{key}`");
        }
        let value = normalise(key, value);
        if let Some(v) = &value {
            check(key, v)?;
        }
        let actor = self.actor.clone();
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let extra: Option<Option<String>> =
            tx.query_row("SELECT extra FROM pages WHERE id = ?1", [page_id], |r| r.get(0)).optional()?;
        let Some(extra) = extra else { return Ok(false) };
        let mut map: Map<String, Value> = extra_from_sql(extra)?;
        let before = map.get(key).cloned();
        match &value {
            Some(v) => {
                map.insert(key.to_string(), v.clone());
            }
            None => {
                map.remove(key);
            }
        }
        if before == value {
            return Ok(true);
        }
        tx.execute("UPDATE pages SET extra = ?1 WHERE id = ?2", params![serde_json::to_string(&map)?, page_id])?;
        log_op(&tx, &actor, Some(page_id), None, "page.field", Some(&serde_json::json!({ "key": key, "value": value }).to_string()))?;
        crate::crdt::commit(tx, &mut self.crdt)?;
        Ok(true)
    }

    /// Create a folder: a page with `isFolder: true`, placed like `create_page` places pages.
    pub fn create_folder(&mut self, parent: Option<&str>, title: &str) -> Result<PageMeta> {
        self.require(Action::Edit)?;
        let mut meta = self.create_page(parent, title)?;
        self.set_page_field(&meta.id, "isFolder", Some(Value::Bool(true)))?;
        meta.extra.insert("isFolder".into(), Value::Bool(true));
        Ok(meta)
    }

    /// Remove a folder but keep what it holds: its children move, in order, to the folder's own
    /// place (its parent, right after it), and then the folder (now empty) goes to the trash.
    /// Returns the ids of the children moved.
    pub fn dissolve_folder(&mut self, folder_id: &str) -> Result<Vec<String>> {
        self.require(Action::Edit)?;
        let Some(meta) = self.page_meta(folder_id)? else { bail!("page does not exist") };
        if meta.trashed_at.is_some() {
            bail!("page is in the trash");
        }
        let parent = meta.parent_id.clone().filter(|p| !p.is_empty() && p != folder_id);
        let parent = match parent {
            Some(p) if self.page_meta(&p)?.is_some_and(|m| m.trashed_at.is_none()) => Some(p),
            _ => None,
        };
        let kids: Vec<String> = self
            .conn
            .prepare("SELECT id FROM pages WHERE parent_id = ?1 AND trashed_at IS NULL AND id <> ?1 ORDER BY sort_key, id")?
            .query_map([folder_id], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let mut after = folder_id.to_string();
        for k in &kids {
            self.move_page(k, parent.as_deref(), Some(&after))?;
            after = k.clone();
        }
        self.trash_page(folder_id)?;
        Ok(kids)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StoreOptions;
    use serde_json::json;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::create(dir.path().join("t.folio"), StoreOptions::default()).unwrap();
        (dir, s)
    }

    #[test]
    fn fields_round_trip_and_empty_values_remove_the_key() {
        let (_d, mut s) = store();
        let p = s.create_page(None, "A").unwrap();
        assert!(s.set_page_field(&p.id, "description", Some(json!("  hola  "))).unwrap());
        assert!(s.set_page_field(&p.id, "tags", Some(json!(["x", " x ", "y", ""]))).unwrap());
        s.set_page_field(&p.id, "cover", Some(json!({"kind": "color", "value": "musgo"}))).unwrap();
        s.set_page_field(
            &p.id,
            "properties",
            Some(json!([{"id": "1", "name": "Estado", "type": "status", "value": "Hecho", "options": DEFAULT_STATUS}])),
        )
        .unwrap();
        let m = s.page_meta(&p.id).unwrap().unwrap();
        assert_eq!(m.extra["description"], json!("hola"));
        assert_eq!(m.extra["tags"], json!(["x", "y"]));
        assert_eq!(m.extra["cover"]["value"], json!("musgo"));
        // the tree sees the same extra
        let t = s.page_tree().unwrap();
        assert_eq!(t[0].meta.extra["tags"], json!(["x", "y"]));
        s.set_page_field(&p.id, "description", Some(json!("   "))).unwrap();
        s.set_page_field(&p.id, "tags", Some(json!([]))).unwrap();
        let m = s.page_meta(&p.id).unwrap().unwrap();
        assert!(!m.extra.contains_key("description"));
        assert!(!m.extra.contains_key("tags"));
        assert!(!s.set_page_field("nope", "description", Some(json!("x"))).unwrap());
    }

    #[test]
    fn bad_keys_and_shapes_are_refused() {
        let (_d, mut s) = store();
        let p = s.create_page(None, "A").unwrap();
        assert!(s.set_page_field(&p.id, "title", Some(json!("x"))).is_err());
        assert!(s.set_page_field(&p.id, "cover", Some(json!({"kind": "video", "value": "x"}))).is_err());
        assert!(s.set_page_field(&p.id, "properties", Some(json!([{"id": "1", "name": "n", "type": "bogus"}]))).is_err());
        assert!(s.set_page_field(&p.id, "isFolder", Some(json!("yes"))).is_err());
        assert!(s.set_page_field(&p.id, "properties", Some(json!([{"id": "1", "name": "n", "type": "text", "visibility": "sometimes"}]))).is_err());
        s.set_page_field(&p.id, "properties", Some(json!([{"id": "1", "name": "Etiquetas", "type": "multi_select", "value": ["a"], "visibility": "hideEmpty"}]))).unwrap();
        s.set_page_field(&p.id, "propsCollapsed", Some(json!(true))).unwrap();
    }

    #[test]
    fn locking_a_page_is_stored_and_unlocking_removes_the_key() {
        let (_d, mut s) = store();
        let p = s.create_page(None, "A").unwrap();
        assert!(!s.page_locked(&p.id).unwrap());
        s.set_page_field(&p.id, "locked", Some(json!(true))).unwrap();
        assert!(s.page_locked(&p.id).unwrap());
        assert!(s.set_page_field(&p.id, "locked", Some(json!("si"))).is_err());
        s.set_page_field(&p.id, "locked", Some(json!(false))).unwrap();
        assert!(!s.page_meta(&p.id).unwrap().unwrap().extra.contains_key("locked"));
        assert!(!s.page_locked("nope").unwrap());
    }

    #[test]
    fn folders_and_dissolving_them_keeps_the_children_in_place() {
        let (_d, mut s) = store();
        let a = s.create_page(None, "A").unwrap();
        let f = s.create_folder(None, "Carpeta").unwrap();
        let z = s.create_page(None, "Z").unwrap();
        assert_eq!(s.page_meta(&f.id).unwrap().unwrap().extra["isFolder"], json!(true));
        let c1 = s.create_page(Some(&f.id), "c1").unwrap();
        let c2 = s.create_page(Some(&f.id), "c2").unwrap();
        let moved = s.dissolve_folder(&f.id).unwrap();
        assert_eq!(moved, [c1.id.clone(), c2.id.clone()]);
        let order: Vec<String> = s.page_tree().unwrap().into_iter().map(|e| e.meta.title).collect();
        assert_eq!(order, ["A", "c1", "c2", "Z"]);
        assert!(s.page_meta(&f.id).unwrap().unwrap().trashed_at.is_some());
        let _ = (a, z);
    }
}
