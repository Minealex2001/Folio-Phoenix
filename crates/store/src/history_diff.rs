//! What changed between two versions of a page, to be read: how many of each kind, and its blocks one after another, with those that went away in their place.

use std::collections::{HashMap, HashSet};

use folio_core::Block;
use folio_i18n::tr;

use crate::history::{BlockChange, SnapshotReason, diff_blocks};

pub fn reason_label(r: SnapshotReason) -> &'static str {
    match r {
        SnapshotReason::Auto => folio_i18n::tr_static!("views-history-reason-auto"),
        SnapshotReason::Manual => folio_i18n::tr_static!("views-history-reason-manual"),
        SnapshotReason::Quill => folio_i18n::tr_static!("views-history-reason-quill"),
        SnapshotReason::BeforeRestore => folio_i18n::tr_static!("views-history-reason-restore"),
    }
}

/// A version's name as it is read: Folio gives some of its own.
pub fn label_said(label: &str) -> String {
    match label {
        "before restore" => folio_i18n::tr!("views-history-label-before-restore").into(),
        "before undo" => folio_i18n::tr!("views-history-label-before-undo").into(),
        other => other.to_string(),
    }
}

/// Net block count change against the previous (older) snapshot: "+3 bloques", "−1 bloque", "sin cambio de tamaño".
/// `None` for the oldest snapshot.
pub fn size_hint(n_blocks: usize, older_n_blocks: Option<usize>) -> Option<String> {
    let old = older_n_blocks?;
    let d = n_blocks as i64 - old as i64;
    Some(match d {
        0 => tr!("views-history-size-same"),
        d if d > 0 => tr!("views-history-size-plus", count = d),
        d => tr!("views-history-size-minus", count = -d),
    })
}

/// How many blocks of each kind of change a diff has.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DiffCounts {
    pub added: usize,
    pub removed: usize,
    pub changed: usize,
    pub moved: usize,
}

impl DiffCounts {
    pub fn total(&self) -> usize {
        self.added + self.removed + self.changed + self.moved
    }

    /// Compact form for a list row: "+3 −1 ~2 ↕1", empty when nothing differs.
    pub fn short(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if self.added > 0 {
            parts.push(format!("+{}", self.added));
        }
        if self.removed > 0 {
            parts.push(format!("−{}", self.removed));
        }
        if self.changed > 0 {
            parts.push(format!("~{}", self.changed));
        }
        if self.moved > 0 {
            parts.push(format!("↕{}", self.moved));
        }
        parts.join(" ")
    }

    /// Sentence for the preview bar: "3 añadidos, 1 eliminado, 2 modificados" or folio_i18n::tr!("views-history-no-changes").
    pub fn summary(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if self.added > 0 {
            parts.push(tr!("views-history-sum-added", count = self.added));
        }
        if self.removed > 0 {
            parts.push(tr!("views-history-sum-removed", count = self.removed));
        }
        if self.changed > 0 {
            parts.push(tr!("views-history-sum-changed", count = self.changed));
        }
        if self.moved > 0 {
            parts.push(tr!("views-history-sum-moved", count = self.moved));
        }
        if parts.is_empty() { folio_i18n::tr!("views-history-no-changes").into() } else { parts.join(", ") }
    }
}

pub fn count_changes(changes: &[BlockChange]) -> DiffCounts {
    let mut c = DiffCounts::default();
    for ch in changes {
        match ch {
            BlockChange::Added { .. } => c.added += 1,
            BlockChange::Removed { .. } => c.removed += 1,
            BlockChange::Changed { .. } => c.changed += 1,
            BlockChange::Moved { .. } => c.moved += 1,
        }
    }
    c
}

// ---------------------------------------------------------------- diff view rows

/// How a row of the diff view differs from the version being previewed.
#[derive(Debug, Clone, PartialEq)]
pub enum RowMark {
    /// Identical in both.
    Same,
    /// In the current page only (added since the version).
    Added,
    /// In the version only (removed since): shown struck through where it was.
    Removed,
    /// Same block, different content: the row shows the current content; `before` is the version's text.
    Changed { before: String, fields: Vec<&'static str> },
    /// Same block, in another place now.
    Moved,
}

impl RowMark {
    pub fn is_change(&self) -> bool {
        !matches!(self, RowMark::Same)
    }
}

/// The rows of the diff view: the current page's blocks in order, with the blocks that only the
/// version has (removed since) put back right after the block that preceded them in the version.
/// `old` is the version, `new` the current page.
pub fn merged_rows(old: &[Block], new: &[Block]) -> (Vec<Block>, Vec<RowMark>) {
    let changes = diff_blocks(old, new);
    let mut changed: HashMap<&str, (&Block, &Vec<&'static str>)> = HashMap::new();
    let mut moved: HashSet<&str> = HashSet::new();
    let mut removed: HashSet<&str> = HashSet::new();
    let mut added: HashSet<&str> = HashSet::new();
    for c in &changes {
        match c {
            BlockChange::Changed { id, before, fields, .. } => {
                changed.insert(id.as_str(), (before, fields));
            }
            BlockChange::Moved { id, .. } => {
                moved.insert(id.as_str());
            }
            BlockChange::Removed { block, .. } => {
                removed.insert(block.id.as_str());
            }
            BlockChange::Added { block, .. } => {
                added.insert(block.id.as_str());
            }
        }
    }
    // removed blocks, keyed by the last version block before them that still exists
    let mut head: Vec<&Block> = Vec::new();
    let mut after: HashMap<&str, Vec<&Block>> = HashMap::new();
    let mut anchor: Option<&str> = None;
    for b in old {
        if removed.contains(b.id.as_str()) {
            match anchor {
                None => head.push(b),
                Some(a) => after.entry(a).or_default().push(b),
            }
        } else {
            anchor = Some(b.id.as_str());
        }
    }
    let mut blocks = Vec::with_capacity(new.len() + removed.len());
    let mut marks = Vec::with_capacity(new.len() + removed.len());
    for b in head {
        blocks.push(b.clone());
        marks.push(RowMark::Removed);
    }
    for b in new {
        let id = b.id.as_str();
        blocks.push(b.clone());
        marks.push(if added.contains(id) {
            RowMark::Added
        } else if let Some((before, fields)) = changed.get(id) {
            RowMark::Changed { before: before.text.clone(), fields: (*fields).clone() }
        } else if moved.contains(id) {
            RowMark::Moved
        } else {
            RowMark::Same
        });
        for r in after.get(id).into_iter().flatten() {
            blocks.push((*r).clone());
            marks.push(RowMark::Removed);
        }
    }
    (blocks, marks)
}

/// Indices of the rows that differ.
pub fn change_rows(marks: &[RowMark]) -> Vec<usize> {
    marks.iter().enumerate().filter(|(_, m)| m.is_change()).map(|(i, _)| i).collect()
}

