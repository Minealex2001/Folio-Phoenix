//! Editing a canvas: every operation the editor offers, with undo and redo.
//!
//! Discrete operations (add, delete, colour…) are one undo step each. Gestures (dragging,
//! resizing, rotating) call [`CanvasDoc::checkpoint`] when they start, change the data freely
//! while the pointer moves, and [`CanvasDoc::commit`] at the end: one undo step for the gesture,
//! none if nothing changed.

use std::collections::{HashMap, HashSet};

use super::geom::{self, Rect};
use super::{CanvasData, Edge, EdgeStyle, Group, Node, NodeType, Pt, ShapeType, Side, Stroke, StrokeKind, new_id};

/// Undo steps kept (the old app kept 50; memory is cheap here and a step is one copy).
pub const MAX_UNDO: usize = 100;
/// Smallest node side, in canvas units.
pub const MIN_SIDE: f64 = 24.;

/// Which handle of the selection box is being dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    N,
    S,
    E,
    W,
    NE,
    NW,
    SE,
    SW,
}

impl Handle {
    pub const ALL: [Handle; 8] = [Handle::NW, Handle::N, Handle::NE, Handle::E, Handle::SE, Handle::S, Handle::SW, Handle::W];
    /// Position on the unit box (0..=1 each way).
    pub fn unit(self) -> (f64, f64) {
        match self {
            Handle::NW => (0., 0.),
            Handle::N => (0.5, 0.),
            Handle::NE => (1., 0.),
            Handle::E => (1., 0.5),
            Handle::SE => (1., 1.),
            Handle::S => (0.5, 1.),
            Handle::SW => (0., 1.),
            Handle::W => (0., 0.5),
        }
    }
}

/// A canvas being edited.
#[derive(Clone, Debug, Default)]
pub struct CanvasDoc {
    pub data: CanvasData,
    undo: Vec<CanvasData>,
    redo: Vec<CanvasData>,
    pending: Option<CanvasData>,
    /// Goes up with every change (the view caches against it; the host saves when it moves).
    pub revision: u64,
}

impl CanvasDoc {
    pub fn new(data: CanvasData) -> Self {
        Self { data, ..Default::default() }
    }

    /// New data from outside (the page undid, another window wrote): history starts again.
    pub fn replace(&mut self, data: CanvasData) {
        self.data = data;
        self.undo.clear();
        self.redo.clear();
        self.pending = None;
        self.revision += 1;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    fn push_undo(&mut self, old: CanvasData) {
        self.undo.push(old);
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// One discrete change: `f` returns whether it changed anything.
    pub fn change(&mut self, f: impl FnOnce(&mut CanvasData) -> bool) -> bool {
        self.commit();
        let before = self.data.clone();
        if f(&mut self.data) && self.data != before {
            self.push_undo(before);
            self.revision += 1;
            true
        } else {
            self.data = before;
            false
        }
    }

    /// A gesture starts: remember the data to undo to.
    pub fn checkpoint(&mut self) {
        if self.pending.is_none() {
            self.pending = Some(self.data.clone());
        }
    }

    /// A gesture changed the data (no undo step yet).
    pub fn touch(&mut self) {
        self.revision += 1;
    }

    /// The gesture ended: one undo step if it changed something.
    pub fn commit(&mut self) -> bool {
        match self.pending.take() {
            Some(old) if old != self.data => {
                self.push_undo(old);
                true
            }
            _ => false,
        }
    }

    /// The gesture was cancelled (Esc): back to where it started.
    pub fn cancel(&mut self) {
        if let Some(old) = self.pending.take() {
            if old != self.data {
                self.revision += 1;
            }
            self.data = old;
        }
    }

    pub fn in_gesture(&self) -> bool {
        self.pending.is_some()
    }

    pub fn undo(&mut self) -> bool {
        self.commit();
        let Some(prev) = self.undo.pop() else { return false };
        let cur = std::mem::replace(&mut self.data, prev);
        self.redo.push(cur);
        self.revision += 1;
        true
    }

    /// Undo the last step and forget it (no redo): a note made for typing and left empty.
    pub fn undo_discard(&mut self) -> bool {
        if self.undo() {
            self.redo.pop();
            true
        } else {
            false
        }
    }

    pub fn redo(&mut self) -> bool {
        self.commit();
        let Some(next) = self.redo.pop() else { return false };
        let cur = std::mem::replace(&mut self.data, next);
        self.undo.push(cur);
        self.revision += 1;
        true
    }

    // ------------------------------------------------------------------ queries

    /// The nodes a move of `ids` carries: their groups, the content of frames (their children and
    /// anything wholly inside them, recursively), never locked nodes.
    pub fn move_set(&self, ids: &[String]) -> Vec<String> {
        let d = &self.data;
        let mut out: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut stack: Vec<String> = ids.to_vec();
        while let Some(id) = stack.pop() {
            if !seen.insert(id.clone()) {
                continue;
            }
            let Some(n) = d.node(&id) else { continue };
            if n.locked {
                continue;
            }
            out.push(id.clone());
            if let Some(g) = &n.group_id {
                stack.extend(d.nodes.iter().filter(|o| o.group_id.as_ref() == Some(g)).map(|o| o.id.clone()));
            }
            if n.ty == NodeType::Frame {
                stack.extend(n.frame_child_ids.iter().cloned());
                // Like Obsidian's groups: whatever lies wholly inside the frame goes with it, even
                // if `frameChildIds` (the old app's list, kept up to date by `refit_frames`) misses it.
                let f = n.rect();
                stack.extend(
                    d.nodes
                        .iter()
                        .filter(|o| o.id != n.id && o.visible)
                        .filter(|o| {
                            let r = o.rect();
                            r.x >= f.x && r.y >= f.y && r.x + r.w <= f.x + f.w && r.y + r.h <= f.y + f.h
                        })
                        .map(|o| o.id.clone()),
                );
            }
        }
        // Keep the nodes' order (z) so callers can rely on it.
        out.sort_by_key(|id| d.node_ix(id).unwrap_or(usize::MAX));
        out
    }

    /// Everything a click on `id` selects: the node, or its whole group.
    pub fn select_set(&self, id: &str) -> Vec<String> {
        let d = &self.data;
        match d.node(id).and_then(|n| n.group_id.clone()) {
            Some(g) => d.nodes.iter().filter(|o| o.group_id.as_ref() == Some(&g)).map(|o| o.id.clone()).collect(),
            None => vec![id.to_string()],
        }
    }

    /// The topmost node under canvas point `p` (`slop` canvas units of tolerance). Frames come
    /// last and only by their edge or title, so what lies on them can be picked.
    pub fn node_at(&self, p: (f64, f64), slop: f64) -> Option<String> {
        let d = &self.data;
        if let Some(n) = d.nodes.iter().rev().filter(|n| n.ty != NodeType::Frame).find(|n| geom::hit_node(n, p, slop)) {
            return Some(n.id.clone());
        }
        d.nodes.iter().rev().filter(|n| n.ty == NodeType::Frame && n.visible).find(|n| geom::hit_frame_edge(n, p, slop.max(4.))).map(|n| n.id.clone())
    }

    /// The innermost group (frame) whose inside holds canvas point `p`: a press on a group's empty
    /// background picks the group, as in Obsidian.
    pub fn frame_at(&self, p: (f64, f64)) -> Option<String> {
        self.data
            .nodes
            .iter()
            .filter(|n| n.ty == NodeType::Frame && geom::hit_node(n, p, 0.))
            .min_by(|a, b| (a.width * a.height).total_cmp(&(b.width * b.height)))
            .map(|n| n.id.clone())
    }

    /// The connector under `p`, if any is within `slop`.
    pub fn edge_at(&self, p: (f64, f64), slop: f64) -> Option<String> {
        let d = &self.data;
        geom::edge_paths(d)
            .into_iter()
            .map(|(i, path)| (i, geom::dist_to_polyline(p, &path.sample(24))))
            .filter(|(_, dist)| *dist <= slop)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| d.edges[i].id.clone())
    }

    /// Nodes touched by a selection rectangle (frames only if it holds them whole).
    pub fn nodes_in(&self, r: &Rect) -> Vec<String> {
        self.data
            .nodes
            .iter()
            .filter(|n| n.visible)
            .filter(|n| {
                let b = geom::node_aabb(n);
                if n.ty == NodeType::Frame { r.contains_rect(&b) } else { r.intersects(&b) }
            })
            .map(|n| n.id.clone())
            .collect()
    }

    /// Bounds of some nodes.
    pub fn bounds_of(&self, ids: &[String]) -> Option<Rect> {
        let mut r: Option<Rect> = None;
        for n in self.data.nodes.iter().filter(|n| ids.contains(&n.id)) {
            let b = geom::node_aabb(n);
            r = Some(r.map_or(b, |r| r.union(&b)));
        }
        r
    }

    // ------------------------------------------------------------------ adding

    /// Add a node (one undo step); it joins the frame it lands in. Returns its id.
    pub fn add_node(&mut self, node: Node) -> String {
        let id = node.id.clone();
        self.change(|d| {
            d.nodes.push(node);
            refit_frames(d, std::slice::from_ref(&id));
            true
        });
        id
    }

    /// Connect two nodes. `None` for a node with itself, a missing node, or a connector that
    /// already joins them the same way.
    pub fn add_edge(&mut self, from: &str, to: &str, style: EdgeStyle) -> Option<String> {
        if from == to || self.data.node(from).is_none() || self.data.node(to).is_none() {
            return None;
        }
        if self.data.edges.iter().any(|e| e.from_node_id == from && e.to_node_id == to) {
            return None;
        }
        let e = Edge::new(new_id(), from, to, style);
        let id = e.id.clone();
        self.change(|d| {
            d.edges.push(e);
            true
        });
        Some(id)
    }

    /// Connect two cards by their sides (dragged from a side's handle; JSON Canvas `fromSide` /
    /// `toSide`), with an arrow at the end. `None` like [`CanvasDoc::add_edge`], or when the same
    /// sides are already joined.
    pub fn add_edge_sides(&mut self, from: &str, from_side: Side, to: &str, to_side: Side, style: EdgeStyle) -> Option<String> {
        if from == to || self.data.node(from).is_none() || self.data.node(to).is_none() {
            return None;
        }
        if self.data.edges.iter().any(|e| e.from_node_id == from && e.to_node_id == to && e.from_side() == Some(from_side) && e.to_side() == Some(to_side)) {
            return None;
        }
        let mut e = Edge::new(new_id(), from, to, style);
        e.set_sides(Some(from_side), Some(to_side));
        let id = e.id.clone();
        self.change(|d| {
            d.edges.push(e);
            true
        });
        Some(id)
    }

    /// A finished pen or highlighter stroke. Returns its id (`None` for no points).
    pub fn add_stroke(&mut self, points: Vec<Pt>, color: &str, width: f64, kind: StrokeKind) -> Option<String> {
        if points.is_empty() {
            return None;
        }
        let id = new_id();
        let s = Stroke { id: id.clone(), points, color: color.to_string(), stroke_width: width, kind, pressures: None, extra: Default::default() };
        self.change(|d| {
            d.strokes.push(s);
            true
        });
        Some(id)
    }

    /// The eraser passed along `path`: every stroke within `r` of it goes (one undo step).
    pub fn erase_along(&mut self, path: &[(f64, f64)], r: f64) -> usize {
        let hit: Vec<usize> = self
            .data
            .strokes
            .iter()
            .enumerate()
            .filter(|(_, s)| path.iter().any(|p| geom::stroke_near(s, *p, r)))
            .map(|(i, _)| i)
            .collect();
        if hit.is_empty() {
            return 0;
        }
        self.change(|d| {
            let mut i = 0;
            d.strokes.retain(|_| {
                let keep = !hit.contains(&i);
                i += 1;
                keep
            });
            true
        });
        hit.len()
    }

    /// The topmost stroke under `p` (`slop` canvas units of tolerance beyond its width).
    pub fn stroke_at(&self, p: (f64, f64), slop: f64) -> Option<String> {
        self.data.strokes.iter().rev().find(|s| geom::stroke_near(s, p, slop + s.stroke_width / 2.)).map(|s| s.id.clone())
    }

    /// Strokes with a point inside a selection rectangle.
    pub fn strokes_in(&self, r: &Rect) -> Vec<String> {
        self.data.strokes.iter().filter(|s| s.points.iter().any(|p| r.contains((p.x, p.y)))).map(|s| s.id.clone()).collect()
    }

    /// Bounds of some strokes.
    pub fn stroke_bounds_of(&self, ids: &[String]) -> Option<Rect> {
        let mut r: Option<Rect> = None;
        for b in self.data.strokes.iter().filter(|s| ids.contains(&s.id)).filter_map(|s| s.bounds()) {
            r = Some(r.map_or(b, |r| r.union(&b)));
        }
        r
    }

    /// Move strokes by a canvas distance (inside a gesture: no undo step).
    pub fn move_strokes(&mut self, ids: &[String], dx: f64, dy: f64) {
        if ids.is_empty() || (dx == 0. && dy == 0.) {
            return;
        }
        for s in self.data.strokes.iter_mut().filter(|s| ids.contains(&s.id)) {
            for p in &mut s.points {
                p.x += dx;
                p.y += dy;
            }
        }
        self.revision += 1;
    }

    /// Strokes the eraser would take at `p` (to show them fading while it passes).
    pub fn strokes_near(&self, p: (f64, f64), r: f64) -> Vec<String> {
        self.data.strokes.iter().filter(|s| geom::stroke_near(s, p, r)).map(|s| s.id.clone()).collect()
    }

    /// Insert a template centred on `at`; returns the new nodes' ids.
    pub fn insert(&mut self, extra: CanvasData, at: (f64, f64)) -> Vec<String> {
        let Some(b) = extra.content_bounds() else { return Vec::new() };
        let (cx, cy) = b.center();
        let (dx, dy) = (at.0 - cx, at.1 - cy);
        let ids: Vec<String> = extra.nodes.iter().map(|n| n.id.clone()).collect();
        self.change(|d| {
            for mut n in extra.nodes {
                n.x += dx;
                n.y += dy;
                d.nodes.push(n);
            }
            d.edges.extend(extra.edges);
            d.groups.extend(extra.groups);
            for mut s in extra.strokes {
                for p in &mut s.points {
                    p.x += dx;
                    p.y += dy;
                }
                d.strokes.push(s);
            }
            true
        });
        ids
    }

    // ------------------------------------------------------------------ changing

    /// Move nodes by a canvas distance (inside a gesture: no undo step). Bezier handles of
    /// connectors whose two ends move go with them.
    pub fn move_by(&mut self, ids: &[String], dx: f64, dy: f64) {
        if ids.is_empty() || (dx == 0. && dy == 0.) {
            return;
        }
        let set: HashSet<&str> = ids.iter().map(String::as_str).collect();
        for n in self.data.nodes.iter_mut().filter(|n| set.contains(n.id.as_str())) {
            n.x += dx;
            n.y += dy;
        }
        for e in self.data.edges.iter_mut().filter(|e| set.contains(e.from_node_id.as_str()) && set.contains(e.to_node_id.as_str())) {
            for v in [&mut e.cp1x, &mut e.cp2x].into_iter().flatten() {
                *v += dx;
            }
            for v in [&mut e.cp1y, &mut e.cp2y].into_iter().flatten() {
                *v += dy;
            }
        }
        self.revision += 1;
    }

    /// After a move: nodes join the frame they now sit in (or leave theirs).
    pub fn refit_frames(&mut self, moved: &[String]) {
        refit_frames(&mut self.data, moved);
    }

    /// Resize `orig` by dragging `handle` by the canvas distance `delta` (inside a gesture).
    /// `keep_ratio`: corners keep the proportions (Shift).
    pub fn resize(&mut self, orig: &Node, handle: Handle, delta: (f64, f64), keep_ratio: bool) {
        let n = resized(orig, handle, delta, keep_ratio);
        if let Some(m) = self.data.node_mut(&orig.id) {
            m.x = n.x;
            m.y = n.y;
            m.width = n.width;
            m.height = n.height;
            self.revision += 1;
        }
    }

    /// Set the rotation of a node (inside a gesture).
    pub fn set_rotation(&mut self, id: &str, rad: f64) {
        if let Some(n) = self.data.node_mut(id) {
            n.rotation = normalize_angle(rad);
            self.revision += 1;
        }
    }

    /// Move a bezier handle (`second`: cp2) of a connector (inside a gesture).
    pub fn set_control(&mut self, edge: &str, second: bool, p: (f64, f64)) {
        if let Some(e) = self.data.edges.iter_mut().find(|e| e.id == edge) {
            if second {
                e.cp2x = Some(p.0);
                e.cp2y = Some(p.1);
            } else {
                e.cp1x = Some(p.0);
                e.cp1y = Some(p.1);
            }
            self.revision += 1;
        }
    }

    /// Delete nodes and connectors (one undo step): connectors of deleted nodes go too, groups
    /// left with one node dissolve, frames forget them.
    pub fn delete(&mut self, nodes: &[String], edges: &[String]) -> bool {
        self.delete_all(nodes, edges, &[])
    }

    /// [`CanvasDoc::delete`] that also takes strokes away (one undo step for all of it).
    pub fn delete_all(&mut self, nodes: &[String], edges: &[String], strokes: &[String]) -> bool {
        if nodes.is_empty() && edges.is_empty() && strokes.is_empty() {
            return false;
        }
        let sset: HashSet<&str> = strokes.iter().map(String::as_str).collect();
        let nodes: Vec<String> = nodes.iter().filter(|id| self.data.node(id).is_some_and(|n| !n.locked)).cloned().collect();
        let set: HashSet<&str> = nodes.iter().map(String::as_str).collect();
        let eset: HashSet<&str> = edges.iter().map(String::as_str).collect();
        self.change(|d| {
            d.strokes.retain(|s| !sset.contains(s.id.as_str()));
            d.nodes.retain(|n| !set.contains(n.id.as_str()));
            d.edges.retain(|e| !eset.contains(e.id.as_str()) && !set.contains(e.from_node_id.as_str()) && !set.contains(e.to_node_id.as_str()));
            for n in &mut d.nodes {
                n.frame_child_ids.retain(|c| !set.contains(c.as_str()));
            }
            repair_groups(d);
            true
        })
    }

    /// Copies of nodes (and the connectors among them, and their groups), `offset` away.
    /// Returns the copies' ids.
    pub fn duplicate(&mut self, ids: &[String], offset: f64) -> Vec<String> {
        let src: Vec<Node> = self.data.nodes.iter().filter(|n| ids.contains(&n.id)).cloned().collect();
        if src.is_empty() {
            return Vec::new();
        }
        let map: HashMap<String, String> = src.iter().map(|n| (n.id.clone(), new_id())).collect();
        let mut gmap: HashMap<String, String> = HashMap::new();
        let mut copies = Vec::new();
        for n in &src {
            let mut c = n.clone();
            c.id = map[&n.id].clone();
            c.x += offset;
            c.y += offset;
            c.locked = false;
            c.group_id = n.group_id.as_ref().map(|g| gmap.entry(g.clone()).or_insert_with(new_id).clone());
            c.frame_child_ids = n.frame_child_ids.iter().filter_map(|k| map.get(k).cloned()).collect();
            copies.push(c);
        }
        let edges: Vec<Edge> = self
            .data
            .edges
            .iter()
            .filter(|e| map.contains_key(&e.from_node_id) && map.contains_key(&e.to_node_id))
            .map(|e| {
                let mut c = e.clone();
                c.id = new_id();
                c.from_node_id = map[&e.from_node_id].clone();
                c.to_node_id = map[&e.to_node_id].clone();
                c.cp1x = c.cp1x.map(|v| v + offset);
                c.cp1y = c.cp1y.map(|v| v + offset);
                c.cp2x = c.cp2x.map(|v| v + offset);
                c.cp2y = c.cp2y.map(|v| v + offset);
                c
            })
            .collect();
        let new_ids: Vec<String> = copies.iter().map(|c| c.id.clone()).collect();
        self.change(|d| {
            d.nodes.extend(copies);
            d.edges.extend(edges);
            for (old, new) in &gmap {
                let name = d.groups.iter().find(|g| &g.id == old).and_then(|g| g.name.clone());
                let kids: Vec<String> = d.nodes.iter().filter(|n| n.group_id.as_ref() == Some(new)).map(|n| n.id.clone()).collect();
                d.groups.push(Group { id: new.clone(), name, child_node_ids: kids, extra: Default::default() });
            }
            repair_groups(d);
            true
        });
        new_ids
    }

    /// Bring nodes to the front (`front`) or send them to the back, keeping their own order.
    pub fn reorder(&mut self, ids: &[String], front: bool) -> bool {
        let set: HashSet<&str> = ids.iter().map(String::as_str).collect();
        self.change(|d| {
            let (mut sel, rest): (Vec<Node>, Vec<Node>) = d.nodes.drain(..).partition(|n| set.contains(n.id.as_str()));
            if front {
                d.nodes = rest;
                d.nodes.append(&mut sel);
            } else {
                sel.extend(rest);
                d.nodes = sel;
            }
            true
        })
    }

    /// Lock or unlock nodes.
    pub fn set_locked(&mut self, ids: &[String], locked: bool) -> bool {
        self.edit_nodes(ids, |n| n.locked = locked)
    }

    /// Group nodes (two or more; nodes already in groups move to the new one).
    pub fn group(&mut self, ids: &[String]) -> Option<String> {
        let ids: Vec<String> = ids.iter().filter(|id| self.data.node(id).is_some()).cloned().collect();
        if ids.len() < 2 {
            return None;
        }
        let gid = new_id();
        self.change(|d| {
            for n in d.nodes.iter_mut().filter(|n| ids.contains(&n.id)) {
                n.group_id = Some(gid.clone());
            }
            d.groups.push(Group { id: gid.clone(), name: None, child_node_ids: ids.clone(), extra: Default::default() });
            repair_groups(d);
            true
        });
        Some(gid)
    }

    /// Dissolve the groups of these nodes.
    pub fn ungroup(&mut self, ids: &[String]) -> bool {
        let gids: HashSet<String> = self.data.nodes.iter().filter(|n| ids.contains(&n.id)).filter_map(|n| n.group_id.clone()).collect();
        if gids.is_empty() {
            return false;
        }
        self.change(|d| {
            for n in &mut d.nodes {
                if n.group_id.as_ref().is_some_and(|g| gids.contains(g)) {
                    n.group_id = None;
                }
            }
            d.groups.retain(|g| !gids.contains(&g.id));
            true
        })
    }

    /// Change some nodes (one undo step).
    pub fn edit_nodes(&mut self, ids: &[String], mut f: impl FnMut(&mut Node)) -> bool {
        self.change(|d| {
            for n in d.nodes.iter_mut().filter(|n| ids.contains(&n.id)) {
                f(n);
            }
            true
        })
    }

    /// Change some connectors (one undo step).
    pub fn edit_edges(&mut self, ids: &[String], mut f: impl FnMut(&mut Edge)) -> bool {
        self.change(|d| {
            for e in d.edges.iter_mut().filter(|e| ids.contains(&e.id)) {
                f(e);
            }
            true
        })
    }

    /// The text of a node (an embedded block keeps it in `folioBlockText`).
    pub fn set_text(&mut self, id: &str, text: &str) -> bool {
        self.edit_nodes(&[id.to_string()], |n| {
            if n.ty == NodeType::FolioBlock {
                n.folio_block_text = Some(text.to_string());
            } else {
                n.text = text.to_string();
            }
        })
    }

    pub fn set_shape(&mut self, ids: &[String], shape: ShapeType) -> bool {
        self.edit_nodes(ids, |n| {
            if n.ty == NodeType::Shape {
                n.shape = shape.clone();
            }
        })
    }

    /// Fill colour of nodes (`None`: the theme's).
    pub fn set_color(&mut self, ids: &[String], color: Option<String>) -> bool {
        self.edit_nodes(ids, |n| n.color = color.clone())
    }

    /// Rotate nodes by `rad` (one undo step).
    pub fn rotate_by(&mut self, ids: &[String], rad: f64) -> bool {
        self.edit_nodes(ids, |n| {
            if !n.locked {
                n.rotation = normalize_angle(n.rotation + rad);
            }
        })
    }
}

/// `orig` after dragging `handle` by `delta` canvas units: the opposite side stays put, also when
/// the node is rotated.
pub fn resized(orig: &Node, handle: Handle, delta: (f64, f64), keep_ratio: bool) -> Node {
    let (s, c) = (-orig.rotation).sin_cos();
    // The drag in the node's own (unrotated) frame.
    let (lx, ly) = (delta.0 * c - delta.1 * s, delta.0 * s + delta.1 * c);
    let (ux, uy) = handle.unit();
    let (mut w, mut h) = (orig.width, orig.height);
    if ux == 1. {
        w += lx;
    } else if ux == 0. {
        w -= lx;
    }
    if uy == 1. {
        h += ly;
    } else if uy == 0. {
        h -= ly;
    }
    if keep_ratio && ux != 0.5 && uy != 0.5 && orig.width > 0. && orig.height > 0. {
        let k = (w / orig.width).max(h / orig.height);
        w = orig.width * k;
        h = orig.height * k;
    }
    w = w.max(MIN_SIDE);
    h = h.max(MIN_SIDE);
    // The fixed point (opposite handle) in local coordinates relative to the centre.
    let fx = (1. - ux - 0.5) * orig.width;
    let fy = (1. - uy - 0.5) * orig.height;
    let (rs, rc) = orig.rotation.sin_cos();
    let rot = |x: f64, y: f64| (x * rc - y * rs, x * rs + y * rc);
    let (ocx, ocy) = orig.rect().center();
    let fixed = {
        let (x, y) = rot(fx, fy);
        (ocx + x, ocy + y)
    };
    // The same point of the new box, relative to the new centre.
    let nfx = (1. - ux - 0.5) * w;
    let nfy = (1. - uy - 0.5) * h;
    let (ax, ay) = rot(nfx, nfy);
    let (ncx, ncy) = (fixed.0 - ax, fixed.1 - ay);
    let mut n = orig.clone();
    n.width = w;
    n.height = h;
    n.x = ncx - w / 2.;
    n.y = ncy - h / 2.;
    n
}

/// An angle in (-π, π].
pub fn normalize_angle(a: f64) -> f64 {
    let t = std::f64::consts::TAU;
    let mut r = a % t;
    if r > std::f64::consts::PI {
        r -= t;
    } else if r <= -std::f64::consts::PI {
        r += t;
    }
    if r.abs() < 1e-9 { 0. } else { r }
}

/// Groups left with fewer than two nodes dissolve; group lists follow the nodes.
fn repair_groups(d: &mut CanvasData) {
    let mut count: HashMap<String, usize> = HashMap::new();
    for n in &d.nodes {
        if let Some(g) = &n.group_id {
            *count.entry(g.clone()).or_default() += 1;
        }
    }
    for n in &mut d.nodes {
        if n.group_id.as_ref().is_some_and(|g| count.get(g).copied().unwrap_or(0) < 2) {
            n.group_id = None;
        }
    }
    let members: HashMap<String, Vec<String>> = d.nodes.iter().filter_map(|n| Some((n.group_id.clone()?, n.id.clone()))).fold(HashMap::new(), |mut m, (g, id)| {
        m.entry(g).or_default().push(id);
        m
    });
    d.groups.retain(|g| members.contains_key(&g.id));
    for g in &mut d.groups {
        g.child_node_ids = members[&g.id].clone();
    }
}

/// [`refit_frames`] for the other editing modules.
pub(super) fn refit(d: &mut CanvasData, moved: &[String]) {
    refit_frames(d, moved);
}

/// Nodes in `moved` join the smallest frame that holds their centre (or leave the one they were in).
fn refit_frames(d: &mut CanvasData, moved: &[String]) {
    for id in moved {
        let Some(n) = d.node(id) else { continue };
        if n.ty == NodeType::Frame {
            continue;
        }
        let c = n.rect().center();
        let target = d
            .nodes
            .iter()
            .filter(|f| f.ty == NodeType::Frame && f.visible && &f.id != id && f.rect().contains(c))
            .min_by(|a, b| (a.width * a.height).total_cmp(&(b.width * b.height)))
            .map(|f| f.id.clone());
        for f in d.nodes.iter_mut().filter(|f| f.ty == NodeType::Frame) {
            let has = f.frame_child_ids.contains(id);
            let should = target.as_deref() == Some(f.id.as_str());
            if has && !should {
                f.frame_child_ids.retain(|k| k != id);
            } else if should && !has {
                f.frame_child_ids.push(id.clone());
            }
        }
    }
}
