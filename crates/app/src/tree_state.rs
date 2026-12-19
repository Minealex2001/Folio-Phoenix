//! Which rows of the page tree are open, remembered per notebook across restarts (the previous Folio
//! kept it per notebook too). Stored like the side panel's state: in the notebook's own `kv` table
//! (`ui.tree_expanded`, a JSON list of page ids), so it travels with the notebook, is encrypted with
//! it, and holds no titles. Ids of pages that no longer exist are dropped whenever the tree is read.
//! A section is the other way round (sections start open): its id here means it is folded.

use std::collections::HashSet;

/// Key in the notebook's `kv` table.
pub const KEY: &str = "ui.tree_expanded";

/// The open rows as stored: only ids of pages that exist (`exists`), sorted so the same set always
/// writes the same bytes.
pub fn prune<'a>(expanded: &'a HashSet<String>, exists: impl Fn(&str) -> bool) -> Vec<&'a str> {
    let mut v: Vec<&str> = expanded.iter().map(String::as_str).filter(|id| exists(id)).collect();
    v.sort_unstable();
    v
}

pub fn encode(ids: &[&str]) -> Vec<u8> {
    serde_json::to_vec(ids).unwrap_or_else(|_| b"[]".to_vec())
}

/// The stored list (lenient: anything unreadable is an empty list, never an error).
pub fn decode(bytes: &[u8]) -> Vec<String> {
    serde_json::from_slice::<Vec<serde_json::Value>>(bytes)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .filter(|s| !s.trim().is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_prunes_and_sorts() {
        let set: HashSet<String> = ["b", "gone", "a"].into_iter().map(String::from).collect();
        let kept = prune(&set, |id| id != "gone");
        assert_eq!(kept, ["a", "b"]);
        assert_eq!(decode(&encode(&kept)), ["a", "b"]);
        assert!(decode(b"not json").is_empty());
        assert_eq!(decode(br#"["x", 3, "", null, "y"]"#), ["x", "y"]);
    }
}
