//! Block id generation in the style the vault data already uses:
//! `<page-uuid>_<block-uuid>` (older blocks look like `<page-uuid>_b0`).

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};

/// A random (version 4) UUID string. Randomness comes from the OS-seeded
/// `RandomState` hasher, which is plenty for block ids and needs no crate.
pub fn uuid_v4() -> String {
    let rand64 = |salt: u64| {
        let mut h = RandomState::new().build_hasher();
        h.write_u64(salt);
        h.finish()
    };
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let hi = rand64(t);
    let lo = rand64(t.rotate_left(32) ^ 0x9E37_79B9_7F4A_7C15);
    format_uuid(hi, lo)
}

fn format_uuid(hi: u64, lo: u64) -> String {
    let hi = (hi & 0xFFFF_FFFF_FFFF_0FFF) | 0x0000_0000_0000_4000; // version 4
    let lo = (lo & 0x3FFF_FFFF_FFFF_FFFF) | 0x8000_0000_0000_0000; // variant 10
    let b = ((hi as u128) << 64) | lo as u128;
    format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        (b >> 96) as u32,
        (b >> 80) as u16,
        (b >> 64) as u16,
        (b >> 48) as u16,
        (b & 0xFFFF_FFFF_FFFF) as u64
    )
}

/// The page-id prefix of existing block ids (`<page>_<block>`), if any.
pub fn page_prefix<'a>(ids: impl IntoIterator<Item = &'a str>) -> Option<String> {
    ids.into_iter()
        .find_map(|id| id.split_once('_').map(|(p, _)| p.to_string()))
        .filter(|p| !p.is_empty())
}

/// New id for a block of the page with prefix `prefix`.
pub fn new_block_id(prefix: &str) -> String {
    format!("{prefix}_{}", uuid_v4())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn uuid_shape() {
        let u = uuid_v4();
        let parts: Vec<_> = u.split('-').collect();
        assert_eq!(
            parts.iter().map(|p| p.len()).collect::<Vec<_>>(),
            [8, 4, 4, 4, 12]
        );
        assert!(u.chars().all(|c| c == '-' || c.is_ascii_hexdigit()));
        assert!(u.chars().all(|c| !c.is_ascii_uppercase()));
        assert_eq!(parts[2].as_bytes()[0], b'4');
        assert!(matches!(parts[3].as_bytes()[0], b'8' | b'9' | b'a' | b'b'));
    }

    #[test]
    fn uuids_are_unique() {
        let set: HashSet<_> = (0..2000).map(|_| uuid_v4()).collect();
        assert_eq!(set.len(), 2000);
    }

    #[test]
    fn ids_follow_page_style() {
        let page = "0db3093a-fd43-4289-83fb-748aaf7f2998";
        let existing = format!("{page}_e39198ba-de00-4961-b6e7-5579bb9678ef");
        assert_eq!(page_prefix([existing.as_str()]).as_deref(), Some(page));
        assert_eq!(page_prefix([format!("{page}_b0").as_str()]).as_deref(), Some(page));
        assert_eq!(page_prefix(["stress-000001"]), None);
        assert_eq!(page_prefix([]), None);
        let id = new_block_id(page);
        assert!(id.starts_with(&format!("{page}_")));
        assert_eq!(id.len(), page.len() + 1 + 36);
    }
}
