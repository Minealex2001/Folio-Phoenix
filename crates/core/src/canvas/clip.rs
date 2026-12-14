//! Copy, cut and paste on a canvas, within one canvas and between canvases (also of other pages).
//!
//! What goes to the clipboard is a small canvas: the copied nodes (with what their frames hold),
//! the connectors between them, their groups and the selected strokes. It travels as JSON with a
//! mark of its own ([`encode`]/[`decode`]), next to a plain text that reads well outside Folio
//! ([`plain_text`]). A paste gives everything fresh ids, so the same clip can be pasted again and
//! again, and it is one undo step.

use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value};

use super::edit::CanvasDoc;
use super::geom::Rect;
use super::{CanvasData, Group, NodeType, new_id};

/// The mark that tells a canvas clip from any other text on the clipboard.
pub const MARK: &str = "folio-canvas-clip";
/// Version of the clip format.
pub const VERSION: i64 = 1;
/// How far each new paste of the same clip lands from the last one, canvas units.
pub const PASTE_STEP: f64 = 24.;

/// The clip as text for the clipboard (`{"folio":"folio-canvas-clip","v":1,"canvas":{…}}`; the
/// canvas is the old app's JSON, so a clip is also readable by anything that reads canvases).
pub fn encode(clip: &CanvasData) -> String {
    let mut o = Map::new();
    o.insert("folio".into(), MARK.into());
    o.insert("v".into(), VERSION.into());
    let canvas: Value = serde_json::from_str(&clip.encode()).unwrap_or(Value::Null);
    o.insert("canvas".into(), canvas);
    Value::Object(o).to_string()
}

/// A clip read back from [`encode`]'s text (`None` for any other text).
pub fn decode(text: &str) -> Option<CanvasData> {
    let t = text.trim();
    if !t.starts_with('{') || !t.contains(MARK) {
        return None;
    }
    let v: Value = serde_json::from_str(t).ok()?;
    let o = v.as_object()?;
    if o.get("folio").and_then(Value::as_str) != Some(MARK) {
        return None;
    }
    let canvas = o.get("canvas")?;
    let d = CanvasData::parse(&canvas.to_string()).ok()?;
    (!d.nodes.is_empty() || !d.strokes.is_empty()).then_some(d)
}

/// The clip as plain text for pasting outside Folio: the text of each element on its own line (to-do
/// blocks with their box), then the connector labels; a short description when nothing has text.
pub fn plain_text(clip: &CanvasData) -> String {
    let mut lines: Vec<String> = Vec::new();
    // Reading order: top to bottom, then left to right.
    let mut nodes: Vec<&super::Node> = clip.nodes.iter().filter(|n| n.ty != NodeType::Frame).collect();
    nodes.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
    for n in clip.nodes.iter().filter(|n| n.ty == NodeType::Frame).chain(nodes) {
        let t = n.shown_text().trim();
        if t.is_empty() {
            continue;
        }
        if super::geom::is_todo(n) {
            lines.push(format!("{} {t}", if n.folio_block_checked == Some(true) { "[x]" } else { "[ ]" }));
        } else {
            lines.push(t.to_string());
        }
    }
    for e in &clip.edges {
        let t = e.label.trim();
        if !t.is_empty() {
            lines.push(t.to_string());
        }
    }
    if lines.is_empty() { format!("[Lienzo: {}]", clip.summary().to_lowercase()) } else { lines.join("\n") }
}

/// Bounds of everything in a clip.
pub fn bounds(clip: &CanvasData) -> Option<Rect> {
    clip.content_bounds()
}

impl CanvasDoc {
    /// The clip of some nodes and strokes: the nodes, what their frames hold, the connectors
    /// between them, the groups they keep and the strokes. `None` when there is nothing.
    pub fn copy(&self, nodes: &[String], strokes: &[String]) -> Option<CanvasData> {
        let d = &self.data;
        // Frames carry their content.
        let mut ids: HashSet<String> = HashSet::new();
        let mut stack: Vec<String> = nodes.to_vec();
        while let Some(id) = stack.pop() {
            let Some(n) = d.node(&id) else { continue };
            if !ids.insert(id) {
                continue;
            }
            if n.ty == NodeType::Frame {
                stack.extend(n.frame_child_ids.iter().cloned());
            }
        }
        let sset: HashSet<&str> = strokes.iter().map(String::as_str).collect();
        let mut clip = CanvasData::default();
        clip.nodes = d.nodes.iter().filter(|n| ids.contains(&n.id)).cloned().collect();
        clip.edges = d.edges.iter().filter(|e| ids.contains(&e.from_node_id) && ids.contains(&e.to_node_id)).cloned().collect();
        clip.strokes = d.strokes.iter().filter(|s| sset.contains(s.id.as_str())).cloned().collect();
        // Groups with at least two members in the clip stay groups.
        let mut count: HashMap<&str, usize> = HashMap::new();
        for n in &clip.nodes {
            if let Some(g) = &n.group_id {
                *count.entry(g.as_str()).or_default() += 1;
            }
        }
        let kept: HashSet<String> = count.into_iter().filter(|(_, c)| *c >= 2).map(|(g, _)| g.to_string()).collect();
        for n in &mut clip.nodes {
            if n.group_id.as_ref().is_some_and(|g| !kept.contains(g)) {
                n.group_id = None;
            }
            n.frame_child_ids.retain(|c| ids.contains(c));
        }
        clip.groups = d
            .groups
            .iter()
            .filter(|g| kept.contains(&g.id))
            .map(|g| Group { child_node_ids: g.child_node_ids.iter().filter(|c| ids.contains(*c)).cloned().collect(), ..g.clone() })
            .collect();
        (!clip.nodes.is_empty() || !clip.strokes.is_empty()).then_some(clip)
    }

    /// Paste a clip moved by `delta` (one undo step): every node, connector, group and stroke gets
    /// a fresh id, so pasting twice gives two copies. Pasted nodes are unlocked and join the frame
    /// they land in. Returns the new nodes' and strokes' ids.
    pub fn paste(&mut self, clip: &CanvasData, delta: (f64, f64)) -> (Vec<String>, Vec<String>) {
        let (dx, dy) = delta;
        let map: HashMap<String, String> = clip.nodes.iter().map(|n| (n.id.clone(), new_id())).collect();
        let gmap: HashMap<String, String> = clip.nodes.iter().filter_map(|n| n.group_id.clone()).map(|g| (g, new_id())).collect();
        let nodes: Vec<super::Node> = clip
            .nodes
            .iter()
            .map(|n| {
                let mut c = n.clone();
                c.id = map[&n.id].clone();
                c.x += dx;
                c.y += dy;
                c.locked = false;
                c.visible = true;
                c.group_id = n.group_id.as_ref().and_then(|g| gmap.get(g).cloned());
                c.frame_child_ids = n.frame_child_ids.iter().filter_map(|k| map.get(k).cloned()).collect();
                c
            })
            .collect();
        let edges: Vec<super::Edge> = clip
            .edges
            .iter()
            .filter(|e| map.contains_key(&e.from_node_id) && map.contains_key(&e.to_node_id))
            .map(|e| {
                let mut c = e.clone();
                c.id = new_id();
                c.from_node_id = map[&e.from_node_id].clone();
                c.to_node_id = map[&e.to_node_id].clone();
                c.cp1x = c.cp1x.map(|v| v + dx);
                c.cp1y = c.cp1y.map(|v| v + dy);
                c.cp2x = c.cp2x.map(|v| v + dx);
                c.cp2y = c.cp2y.map(|v| v + dy);
                c
            })
            .collect();
        let strokes: Vec<super::Stroke> = clip
            .strokes
            .iter()
            .map(|s| {
                let mut c = s.clone();
                c.id = new_id();
                for p in &mut c.points {
                    p.x += dx;
                    p.y += dy;
                }
                c
            })
            .collect();
        let groups: Vec<Group> = gmap
            .iter()
            .map(|(old, new)| {
                let name = clip.groups.iter().find(|g| &g.id == old).and_then(|g| g.name.clone());
                let extra = clip.groups.iter().find(|g| &g.id == old).map(|g| g.extra.clone()).unwrap_or_default();
                let kids = nodes.iter().filter(|n| n.group_id.as_ref() == Some(new)).map(|n| n.id.clone()).collect();
                Group { id: new.clone(), name, child_node_ids: kids, extra }
            })
            .collect();
        let node_ids: Vec<String> = nodes.iter().map(|n| n.id.clone()).collect();
        let stroke_ids: Vec<String> = strokes.iter().map(|s| s.id.clone()).collect();
        // Nodes a pasted frame holds stay in it; the rest join the frame they land in.
        let held: HashSet<String> = nodes.iter().flat_map(|n| n.frame_child_ids.iter().cloned()).collect();
        let loose: Vec<String> = node_ids.iter().filter(|id| !held.contains(*id)).cloned().collect();
        if node_ids.is_empty() && stroke_ids.is_empty() {
            return (node_ids, stroke_ids);
        }
        self.change(|d| {
            d.nodes.extend(nodes);
            d.edges.extend(edges);
            d.groups.extend(groups);
            d.strokes.extend(strokes);
            super::edit::refit(d, &loose);
            true
        });
        (node_ids, stroke_ids)
    }
}
