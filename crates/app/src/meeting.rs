//! The meeting model lives in `folio-core` ([`folio_core::meeting`], shared with the phone); here, what needs a task.

pub use folio_core::meeting::*;
use serde_json::{Value, json};

/// The JSON `text` of a `task` block made from an action item (the old app's shape: `v`, `title`,
/// `status: todo`, `createdFromBlockId`, `aiContextPageId`, plus `dueDate` and `assignee` when known).
pub fn task_text_for(a: &ActionItem, page_id: &str, meeting_block_id: &str) -> String {
    let mut raw = crate::task_block::apply("", &crate::task_block::Edit::Title(a.title.clone())).unwrap_or_default();
    if let Some(d) = a.due.as_deref().and_then(folio_store::queries::normalize_due) {
        raw = crate::task_block::apply(&raw, &crate::task_block::Edit::Due(Some(d))).unwrap_or(raw);
    }
    let mut v: Value = serde_json::from_str(&raw).unwrap_or_else(|_| json!({}));
    if let Some(o) = v.as_object_mut() {
        if let Some(who) = a.assignee.as_deref().filter(|w| !w.is_empty()) {
            o.insert("assignee".into(), who.into());
        }
        o.insert("createdFromBlockId".into(), meeting_block_id.into());
        o.insert("aiContextPageId".into(), page_id.into());
    }
    v.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_becomes_a_task_with_the_old_json() {
        let a = ActionItem { title: "Medir la latencia".into(), assignee: Some("Luis".into()), due: Some("2026-12-11".into()), ..Default::default() };
        let raw = task_text_for(&a, "p", "p_m1");
        let v: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!((v["v"].as_i64(), v["title"].as_str(), v["status"].as_str()), (Some(4), Some("Medir la latencia"), Some("todo")));
        assert_eq!((v["dueDate"].as_str(), v["assignee"].as_str()), (Some("2026-12-11"), Some("Luis")));
        assert_eq!((v["createdFromBlockId"].as_str(), v["aiContextPageId"].as_str()), (Some("p_m1"), Some("p")));
        assert_eq!(crate::task_block::parse(&raw).unwrap().title, "Medir la latencia");
    }
}
