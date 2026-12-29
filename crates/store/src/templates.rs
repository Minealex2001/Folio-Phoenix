//! Page templates of a notebook: a page (and, if wanted, those under it) kept to start others from. They live in the
//! notebook (table `templates`), encrypted with it, and travel to the person's other devices as records of the CRDT
//! document `tpl` (`crdt/rec.rs`): a field each, the content (`body`) as one.
//!
//! Folio's own templates are not here: the app makes them, in the language of the moment.
//!
//! A template is a copy: nothing in it follows the page it came from, nor do the pages made with it. The files its
//! blocks show stay in the notebook as long as the template does (`attachments_mentioned`).

use std::collections::HashMap;

use anyhow::{Result, bail};
use folio_core::Block;
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::bulk::NewPage;
use crate::roles::Action;
use crate::store::{Store, now_ms};

/// Pages one template may hold.
pub const TEMPLATE_PAGES_MAX: usize = 200;

/// What the page says of itself that a page made from it says too. Not what it is in the tree, nor its lock.
const KEEP: [&str; 5] = ["description", "cover", "properties", "tags", "fullWidth"];

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TemplatePage {
    /// Only to tell the pages of a template apart (links between them, and `parent`).
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub extra: Map<String, Value>,
    #[serde(default)]
    pub blocks: Vec<Block>,
}

/// What a template holds: its page first, then those under it, parents before children.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TemplateBody {
    pub pages: Vec<TemplatePage>,
}

impl TemplateBody {
    pub fn blocks(&self) -> usize {
        self.pages.iter().map(|p| p.blocks.len()).sum()
    }

    fn check(&self) -> Result<()> {
        let mut seen = std::collections::HashSet::new();
        for (i, p) in self.pages.iter().enumerate() {
            let placed = match &p.parent {
                None => i == 0,
                Some(q) => i > 0 && seen.contains(q.as_str()),
            };
            if !placed || !seen.insert(p.id.as_str()) {
                bail!("the pages of the template are not a tree");
            }
        }
        if self.pages.is_empty() || self.pages.len() > TEMPLATE_PAGES_MAX {
            bail!("a template has between 1 and {TEMPLATE_PAGES_MAX} pages");
        }
        Ok(())
    }

    /// The pages to create, with ids of their own, the first under `parent` and called `title` if given. Links between
    /// the pages of the template lead to the new ones.
    pub fn new_pages(&self, parent: Option<&str>, title: Option<&str>) -> Vec<NewPage> {
        let ids: HashMap<&str, String> = self.pages.iter().map(|p| (p.id.as_str(), uuid::Uuid::new_v4().to_string())).collect();
        let links: Vec<(String, String)> = ids.iter().map(|(old, new)| (format!("folio://open/{old}"), format!("folio://open/{new}"))).collect();
        let relink = |s: &str| {
            let mut s = s.to_string();
            for (old, new) in links.iter().filter(|_| s.contains("folio://open/")).collect::<Vec<_>>() {
                s = s.replace(old, new);
            }
            // A block that shows a page of the template, by its id alone.
            ids.get(s.as_str()).cloned().unwrap_or(s)
        };
        self.pages
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let blocks: Vec<Block> = p.blocks.iter().map(|b| Block { text: relink(&b.text), extra: strings(&b.extra, &relink), ..b.clone() }).collect();
                NewPage {
                    id: ids[p.id.as_str()].clone(),
                    parent: match &p.parent {
                        Some(q) => ids.get(q.as_str()).cloned(),
                        None => parent.map(str::to_string),
                    },
                    title: title.filter(|_| i == 0).unwrap_or(&p.title).to_string(),
                    emoji: p.emoji.clone(),
                    extra: p.extra.clone(),
                    attachment_refs: Vec::new(),
                    blocks,
                }
            })
            .collect()
    }
}

/// `m` with `f` over every string in it.
fn strings(m: &Map<String, Value>, f: &dyn Fn(&str) -> String) -> Map<String, Value> {
    fn go(v: &Value, f: &dyn Fn(&str) -> String) -> Value {
        match v {
            Value::String(s) => Value::String(f(s)),
            Value::Array(a) => Value::Array(a.iter().map(|x| go(x, f)).collect()),
            Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), go(x, f))).collect()),
            v => v.clone(),
        }
    }
    m.iter().map(|(k, v)| (k.clone(), go(v, f))).collect()
}

/// A template without its content, for the gallery.
#[derive(Debug, Clone, PartialEq)]
pub struct TemplateInfo {
    pub id: String,
    pub name: String,
    pub emoji: Option<String>,
    /// `personal`, `work`, `study`, `home`, or whatever an older Folio wrote ('' = none).
    pub category: String,
    pub description: String,
    pub created_at: i64,
    pub blocks: usize,
}

impl Store {
    pub fn templates(&self) -> Result<Vec<TemplateInfo>> {
        let mut st = self.conn.prepare("SELECT id, name, emoji, category, description, created_at, body FROM templates")?;
        let mut out: Vec<TemplateInfo> = st
            .query_map([], |r| {
                Ok(TemplateInfo {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    emoji: Some(r.get::<_, String>(2)?).filter(|e| !e.is_empty()),
                    category: r.get(3)?,
                    description: r.get(4)?,
                    created_at: r.get(5)?,
                    blocks: serde_json::from_str::<TemplateBody>(&r.get::<_, String>(6)?).map_or(0, |b| b.blocks()),
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        out.sort_by(|a, b| folio_core::fold(&a.name).cmp(&folio_core::fold(&b.name)).then(a.id.cmp(&b.id)));
        Ok(out)
    }

    /// What a template holds. `None`: there is no such template, or a newer Folio wrote it another way.
    pub fn template_body(&self, id: &str) -> Result<Option<TemplateBody>> {
        let b: Option<String> = self.conn.prepare_cached("SELECT body FROM templates WHERE id = ?1")?.query_row([id], |r| r.get(0)).optional()?;
        Ok(b.and_then(|b| serde_json::from_str::<TemplateBody>(&b).ok()).filter(|b| b.check().is_ok()))
    }

    /// A copy of a page as the content of a template, `with_children` also of the pages under it. Recordings of meetings
    /// stay out, and copies of a synced block no longer follow the others.
    pub fn template_from_page(&self, page: &str, with_children: bool) -> Result<TemplateBody> {
        let tree = self.page_tree()?;
        let Some(at) = tree.iter().position(|e| e.meta.id == page) else { bail!("the page does not exist") };
        let n = if with_children { tree[at + 1..].iter().take_while(|e| e.depth > tree[at].depth).count() } else { 0 };
        let mut pages = Vec::with_capacity(n + 1);
        for (i, e) in tree[at..=at + n].iter().enumerate() {
            let mut blocks = self.load_blocks(&e.meta.id)?;
            blocks.retain(|b| b.kind != "meeting_note");
            // Only what the columns point at needs a name.
            let named: std::collections::HashSet<String> = blocks.iter().filter(|b| b.kind == folio_core::columns::LIST).flat_map(|b| folio_core::columns::refs(&b.text)).collect();
            for b in &mut blocks {
                if !named.contains(&b.id) {
                    b.id.clear();
                }
                b.extra.remove("syncGroupId");
            }
            pages.push(TemplatePage {
                id: e.meta.id.clone(),
                parent: e.meta.parent_id.clone().filter(|_| i > 0),
                title: e.meta.title.clone(),
                emoji: e.meta.emoji.clone(),
                extra: e.meta.extra.iter().filter(|(k, _)| KEEP.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect(),
                blocks,
            });
        }
        let body = TemplateBody { pages };
        body.check()?;
        Ok(body)
    }

    /// Keep a template: a new one (`id: None`), or over the one there is. Returns its id.
    pub fn put_template(&mut self, id: Option<&str>, name: &str, emoji: Option<&str>, category: &str, description: &str, body: &TemplateBody) -> Result<String> {
        self.require(Action::Edit)?;
        body.check()?;
        let id = id.map_or_else(|| uuid::Uuid::new_v4().to_string(), str::to_string);
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO templates(id, name, emoji, category, description, created_at, body) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET name = ?2, emoji = ?3, category = ?4, description = ?5, body = ?7",
            params![id, name.trim(), emoji.unwrap_or_default(), category, description.trim(), now_ms(), serde_json::to_string(body)?],
        )?;
        crate::crdt::commit(tx, &mut self.crdt)?;
        Ok(id)
    }

    /// Returns false if there was no such template.
    pub fn rename_template(&mut self, id: &str, name: &str, category: &str) -> Result<bool> {
        self.require(Action::Edit)?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let n = tx.execute("UPDATE templates SET name = ?2, category = ?3 WHERE id = ?1", params![id, name.trim(), category])?;
        crate::crdt::commit(tx, &mut self.crdt)?;
        Ok(n > 0)
    }

    pub fn delete_template(&mut self, id: &str) -> Result<bool> {
        self.require(Action::Edit)?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let n = tx.execute("DELETE FROM templates WHERE id = ?1", [id])?;
        crate::crdt::commit(tx, &mut self.crdt)?;
        Ok(n > 0)
    }

    /// Create the pages of a template under `parent` (`None`: at the top, or in the first section if there are). Returns
    /// the first page's id.
    pub fn use_template(&mut self, body: &TemplateBody, parent: Option<&str>, title: Option<&str>) -> Result<String> {
        self.require(Action::Edit)?;
        body.check()?;
        let first = match parent {
            None => self.sections()?.into_iter().next().map(|s| s.id),
            Some(_) => None,
        };
        let pages = body.new_pages(parent.or(first.as_deref()), title);
        self.insert_pages(&pages, &|| false)?;
        Ok(pages[0].id.clone())
    }

    /// A copy of a page right after it, `with_children` also of the pages under it, called `title`. What a template
    /// leaves out, it leaves out too: recordings of meetings, and following the other copies of a synced block.
    /// Returns the new page's id.
    pub fn duplicate_page(&mut self, page: &str, with_children: bool, title: &str) -> Result<String> {
        self.require(Action::Edit)?;
        let body = self.template_from_page(page, with_children)?;
        let tree = self.page_tree()?;
        let folders: std::collections::HashSet<&str> = tree.iter().filter(|e| e.meta.extra.get("isFolder") == Some(&Value::Bool(true))).map(|e| e.meta.id.as_str()).collect();
        let parent = tree.iter().find(|e| e.meta.id == page).and_then(|e| e.meta.parent_id.clone());
        let mut pages = body.new_pages(parent.as_deref(), Some(title));
        for (new, old) in pages.iter_mut().zip(&body.pages) {
            if folders.contains(old.id.as_str()) {
                new.extra.insert("isFolder".into(), Value::Bool(true));
            }
        }
        self.insert_pages(&pages, &|| false)?;
        let id = pages.swap_remove(0).id;
        self.move_page(&id, parent.as_deref(), Some(page))?;
        Ok(id)
    }
}

/// A template of the previous Folio (`vault/templates/*.json`, `pageTemplates`, or a `.folio-template` file).
pub(crate) fn of_old(v: &Value) -> Option<(String, TemplateInfo, TemplateBody)> {
    let text = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().trim().to_string();
    let mut blocks: Vec<Block> = v.get("blocks")?.as_array()?.iter().filter_map(|b| serde_json::from_value(b.clone()).ok()).collect();
    for b in &mut blocks {
        b.id.clear();
        b.extra.remove("syncGroupId");
    }
    let name = text("name");
    let emoji = Some(text("emoji")).filter(|e| !e.is_empty());
    let id = Some(text("id")).filter(|i| !i.is_empty()).unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let info = TemplateInfo {
        id: id.clone(),
        name: name.clone(),
        emoji: emoji.clone(),
        category: category_of_old(&text("category")).to_string(),
        description: text("description"),
        created_at: v.get("createdAtMs").and_then(Value::as_i64).unwrap_or_else(now_ms),
        blocks: blocks.len(),
    };
    Some((id, info, TemplateBody { pages: vec![TemplatePage { id: "t".into(), title: name, emoji, blocks, ..Default::default() }] }))
}

/// The name of a template file: `<name>.folio-template`, the previous Folio's.
const FILE_VERSION: i64 = 1;

/// A template as a `.folio-template` file. The first page as the previous Folio wrote it, which can open it; the pages
/// under it, in `pages`, which it does not look at.
pub fn template_to_file(info: &TemplateInfo, body: &TemplateBody) -> Result<Vec<u8>> {
    let first = body.pages.first().map(|p| p.blocks.as_slice()).unwrap_or_default();
    let blocks: Vec<Block> = first.iter().enumerate().map(|(i, b)| Block { id: format!("b{i}"), ..b.clone() }).collect();
    let mut v = serde_json::json!({
        "folioTemplateVersion": FILE_VERSION,
        "id": info.id, "name": info.name, "category": info.category, "description": info.description,
        "createdAtMs": info.created_at, "blocks": blocks, "pages": body.pages,
    });
    if let Some(e) = &info.emoji {
        v["emoji"] = e.as_str().into();
    }
    Ok(serde_json::to_vec_pretty(&v)?)
}

/// What a `.folio-template` file holds, of this Folio or the previous one. `None`: it is not one.
pub fn template_from_file(bytes: &[u8]) -> Option<(TemplateInfo, TemplateBody)> {
    let v: Value = serde_json::from_slice(bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes)).ok()?;
    v.get("folioTemplateVersion")?;
    let (_, mut info, old) = of_old(&v)?;
    let body = v.get("pages").and_then(|p| serde_json::from_value(p.clone()).ok()).map(|pages| TemplateBody { pages }).filter(|b| b.check().is_ok()).unwrap_or(old);
    info.blocks = body.blocks();
    Some((info, body))
}

/// The four categories there are now, for the fourteen there were. What the person wrote stays.
fn category_of_old(c: &str) -> &str {
    match c {
        "work" | "meetings" | "projects" | "business" | "marketing" | "development" | "design" => "work",
        "personal" | "journal" | "health" | "productivity" | "creative" => "personal",
        "education" | "study" | "research" => "study",
        "home" | "travel" | "finance" => "home",
        c => c,
    }
}

impl Store {
    /// Keep the templates of a notebook of the previous Folio. Returns how many.
    pub(crate) fn import_old_templates(&mut self, found: &[Value]) -> Result<usize> {
        self.require(Action::Edit)?;
        let mut n = 0;
        for (id, i, body) in found.iter().filter_map(of_old) {
            self.put_template(Some(&id), &i.name, i.emoji.as_deref(), &i.category, &i.description, &body)?;
            n += 1;
        }
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::StoreOptions;

    fn store(dir: &tempfile::TempDir, name: &str) -> Store {
        Store::create(dir.path().join(name), StoreOptions { device: Some(name.into()), ..Default::default() }).unwrap()
    }

    fn para(text: &str, extra: Value) -> Block {
        let Value::Object(extra) = extra else { unreachable!() };
        Block { id: String::new(), kind: "paragraph".into(), text: text.into(), depth: 0, checked: None, extra }
    }

    #[test]
    fn a_page_is_duplicated_right_after_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store(&dir, "a");
        let f = s.create_folder(None, "Casa").unwrap().id;
        let kid = s.create_page(Some(&f), "Plano").unwrap().id;
        s.insert_block(&kid, None, None, &Block { id: "k".into(), ..para(&format!("[yo](folio://open/{kid})"), json!({})) }).unwrap();
        s.create_page(None, "Fin").unwrap();
        let new = s.duplicate_page(&f, true, "Casa (copia)").unwrap();
        let tree = s.page_tree().unwrap();
        assert_eq!(tree.iter().map(|e| e.meta.title.as_str()).collect::<Vec<_>>(), ["Casa", "Plano", "Casa (copia)", "Plano", "Fin"]);
        assert_eq!((tree[2].meta.id.as_str(), tree[2].meta.extra.get("isFolder")), (new.as_str(), Some(&json!(true))));
        let own = tree[3].meta.id.clone();
        assert!(s.load_blocks(&own).unwrap().iter().any(|b| b.text == format!("[yo](folio://open/{own})")), "a link to itself leads to the copy");
    }

    #[test]
    fn a_page_and_those_under_it_become_a_template_and_pages_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store(&dir, "a");
        let page = |id: &str, parent: Option<&str>, blocks| NewPage {
            id: id.into(),
            parent: parent.map(Into::into),
            title: id.into(),
            emoji: None,
            extra: json!({"tags": ["x"], "locked": true}).as_object().unwrap().clone(),
            blocks,
            attachment_refs: Vec::new(),
        };
        s.insert_pages(
            &[page("root", None, vec![para("see [it](folio://open/kid)", json!({"syncGroupId": "g", "color": "red"}))]), page("kid", Some("root"), vec![para("back [up](folio://open/root#b)", json!({}))]), page("other", None, vec![])],
            &|| false,
        )
        .unwrap();
        assert_eq!(s.template_from_page("root", false).unwrap().pages.len(), 1);
        let body = s.template_from_page("root", true).unwrap();
        assert_eq!((body.pages.len(), body.blocks()), (2, 2));
        let id = s.put_template(None, " Mine ", Some("🗂️"), "work", "", &body).unwrap();
        let t = s.templates().unwrap().remove(0);
        assert_eq!((t.name.as_str(), t.emoji.as_deref(), t.blocks), ("Mine", Some("🗂️"), 2));
        let body = s.template_body(&id).unwrap().unwrap();
        let new = s.use_template(&body, Some("other"), Some("Again")).unwrap();
        let tree = s.page_tree().unwrap();
        let at = tree.iter().position(|e| e.meta.id == new).unwrap();
        let (first, kid) = (&tree[at].meta, &tree[at + 1].meta);
        assert_eq!((first.title.as_str(), first.parent_id.as_deref(), kid.title.as_str(), kid.parent_id.as_deref()), ("Again", Some("other"), "kid", Some(new.as_str())));
        assert!(!first.extra.contains_key("locked") && first.extra.contains_key("tags"));
        let b = s.load_blocks(&new).unwrap().remove(0);
        assert_eq!(b.text, format!("see [it](folio://open/{})", kid.id));
        assert!(!b.extra.contains_key("syncGroupId") && b.extra.contains_key("color"));
        assert_eq!(s.load_blocks(&kid.id).unwrap()[0].text, format!("back [up](folio://open/{new}#b)"));
        let info = s.templates().unwrap().remove(0);
        let file = template_to_file(&info, &body).unwrap();
        assert_eq!(template_from_file(&file).unwrap(), (info, body));
        assert!(template_from_file(b"{}").is_none());
        assert!(s.rename_template(&id, "Yours", "home").unwrap());
        assert!(s.delete_template(&id).unwrap() && !s.delete_template(&id).unwrap());
    }

    #[test]
    fn templates_reach_the_other_device_and_so_does_deleting_one() {
        let dir = tempfile::tempdir().unwrap();
        let (mut a, mut b) = (store(&dir, "a"), store(&dir, "b"));
        let p = a.create_page(None, "p").unwrap().id;
        let hash = "a".repeat(64);
        let mut body = a.template_from_page(&p, false).unwrap();
        body.pages[0].blocks.push(para("", json!({"url": format!("attachments/{hash}.png")})));
        let id = a.put_template(None, "One", None, "", "", &body).unwrap();
        assert!(a.sync_attachments_referenced().unwrap().contains(&hash), "its files travel too");
        let r = b.crdt_import(&a.crdt_export_all().unwrap()).unwrap();
        assert!(r.tree && r.rejected.is_empty());
        assert_eq!(b.template_body(&id).unwrap(), Some(body));
        // Each changes a field: both stay.
        a.conn.execute("UPDATE templates SET description = 'said'", []).unwrap();
        b.rename_template(&id, "Two", "work").unwrap();
        for _ in 0..2 {
            let x = a.crdt_export_all().unwrap();
            b.crdt_import(&x).unwrap();
            let x = b.crdt_export_all().unwrap();
            a.crdt_import(&x).unwrap();
        }
        assert_eq!(a.templates().unwrap(), b.templates().unwrap());
        assert_eq!((a.templates().unwrap()[0].name.as_str(), a.templates().unwrap()[0].description.as_str()), ("Two", "said"));
        assert!(a.check_crdt_consistency().unwrap().is_empty());
        b.delete_template(&id).unwrap();
        let x = b.crdt_export_all().unwrap();
        a.crdt_import(&x).unwrap();
        assert!(a.templates().unwrap().is_empty());
    }

    #[test]
    fn one_that_is_not_a_tree_is_not_kept_and_old_ones_come() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = store(&dir, "a");
        let p = |id: &str, parent: Option<&str>| TemplatePage { id: id.into(), parent: parent.map(Into::into), ..Default::default() };
        for pages in [vec![], vec![p("a", Some("b"))], vec![p("a", None), p("b", None)], vec![p("a", None), p("b", Some("c"))], vec![p("a", None), p("a", Some("a"))]] {
            assert!(s.put_template(None, "x", None, "", "", &TemplateBody { pages }).is_err());
        }
        let old = json!({"id": "old", "name": "Acta", "category": "meetings", "createdAtMs": 5, "blocks": [{"id": "b", "type": "h1", "text": "Hola", "syncGroupId": "g"}]});
        assert_eq!(s.import_old_templates(&[old, json!({"nothing": 1})]).unwrap(), 1);
        assert_eq!(s.templates().unwrap()[0].category, "work");
        assert_eq!(s.template_body("old").unwrap().unwrap().pages[0].blocks[0].text, "Hola");
    }
}
