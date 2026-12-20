//! The `drive` block as the exports see it: visual folders of attached files. The block text is
//! the old app's JSON (`{"v":1,"viewType":…,"folders":[{id,name,parentId?}],"entries":[{id,name,
//! url,folderId?,sizeBytes?}]}`); this reads it as a tree for the readable output and rewrites the
//! entry addresses when files are exported or imported. Nothing else of the JSON is touched.

use serde_json::Value;

pub enum Node {
    Folder { name: String, children: Vec<Node> },
    File { name: String, url: String, size: Option<u64> },
}

fn str_of<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("").trim()
}

/// The tree of a drive block (folders first, then files, each by name). `None` when the text is
/// not a drive (then the exports fall back to the generic output).
pub fn tree(text: &str) -> Option<Vec<Node>> {
    if text.trim().is_empty() {
        return Some(Vec::new());
    }
    let v: Value = serde_json::from_str(text).ok()?;
    let obj = v.as_object()?;
    let folders: Vec<&Value> = obj.get("folders").and_then(Value::as_array).map(|a| a.iter().filter(|f| !str_of(f, "id").is_empty()).collect()).unwrap_or_default();
    let entries: Vec<&Value> = obj.get("entries").and_then(Value::as_array).map(|a| a.iter().filter(|e| !str_of(e, "id").is_empty() && !str_of(e, "url").is_empty()).collect()).unwrap_or_default();
    let known = |id: &str| folders.iter().any(|f| str_of(f, "id") == id);
    fn walk(parent: Option<&str>, folders: &[&Value], entries: &[&Value], known: &dyn Fn(&str) -> bool, depth: usize) -> Vec<Node> {
        let mut out = Vec::new();
        if depth < 32 {
            let mut fs: Vec<&&Value> = folders
                .iter()
                .filter(|f| {
                    let p = f.get("parentId").and_then(Value::as_str).filter(|p| known(p) && *p != str_of(f, "id"));
                    p == parent
                })
                .collect();
            fs.sort_by_key(|f| str_of(f, "name").to_lowercase());
            for f in fs {
                let name = str_of(f, "name");
                out.push(Node::Folder { name: if name.is_empty() { folio_i18n::tr!("store-export-no-name") } else { name.to_string() }, children: walk(Some(str_of(f, "id")), folders, entries, known, depth + 1) });
            }
        }
        let mut es: Vec<&&Value> = entries
            .iter()
            .filter(|e| {
                let p = e.get("folderId").and_then(Value::as_str).filter(|p| known(p));
                p == parent
            })
            .collect();
        es.sort_by_key(|e| str_of(e, "name").to_lowercase());
        for e in es {
            let url = str_of(e, "url").to_string();
            let name = match str_of(e, "name") {
                "" => url.rsplit('/').next().unwrap_or("archivo").to_string(),
                n => n.to_string(),
            };
            out.push(Node::File { name, url, size: e.get("sizeBytes").and_then(Value::as_u64) });
        }
        out
    }
    Some(walk(None, &folders, &entries, &known, 0))
}

/// "12 B", "3,4 KB", "1,2 MB" (Spanish decimal comma).
pub fn size_label(bytes: u64) -> String {
    const U: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut v = bytes as f64 / 1024.;
    let mut i = 0;
    while v >= 1024. && i < U.len() - 1 {
        v /= 1024.;
        i += 1;
    }
    format!("{v:.1} {}", U[i]).replace('.', ",")
}

/// The block text with every entry's `url` passed through `f`; the rest is kept as it was
/// (key order and unknown fields included). Text that is not a drive is returned unchanged.
pub fn rewrite_urls(text: &str, f: &mut dyn FnMut(&str) -> String) -> String {
    let Ok(mut v) = serde_json::from_str::<Value>(text) else { return text.to_string() };
    let Some(entries) = v.get_mut("entries").and_then(Value::as_array_mut) else { return text.to_string() };
    for e in entries {
        if let Some(u) = e.get("url").and_then(Value::as_str).map(str::to_string) {
            let new = f(&u);
            if new != u {
                e["url"] = Value::String(new);
            }
        }
    }
    serde_json::to_string(&v).unwrap_or_else(|_| text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const D: &str = r#"{"v":1,"viewType":"grid","folders":[{"id":"f1","name":"Docs"},{"id":"f2","name":"Sub","parentId":"f1"}],"entries":[{"id":"e1","name":"b.pdf","url":"attachments/1.pdf","sizeBytes":2048,"folderId":"f2"},{"id":"e2","name":"a.png","url":"attachments/2.png"}],"x":1}"#;

    #[test]
    fn the_tree_puts_folders_first_and_follows_parents() {
        let t = tree(D).unwrap();
        assert_eq!(t.len(), 2);
        assert!(matches!(&t[0], Node::Folder { name, children } if name == "Docs" && matches!(&children[0], Node::Folder { name, children } if name == "Sub" && children.len() == 1)));
        assert!(matches!(&t[1], Node::File { name, .. } if name == "a.png"));
        assert!(tree("").unwrap().is_empty());
        assert!(tree("nope").is_none());
    }

    #[test]
    fn urls_are_rewritten_and_the_rest_kept() {
        let out = rewrite_urls(D, &mut |u| format!("assets/{}", u.trim_start_matches("attachments/")));
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["entries"][0]["url"], "assets/1.pdf");
        assert_eq!(v["x"], 1);
        assert_eq!(rewrite_urls("nope", &mut |u| u.to_string()), "nope");
    }

    #[test]
    fn sizes() {
        assert_eq!(size_label(10), "10 B");
        assert_eq!(size_label(1536), "1,5 KB");
    }
}
