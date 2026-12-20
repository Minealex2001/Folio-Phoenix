//! JSON Canvas (`.canvas`, Obsidian's open format) to and from a Folio canvas block.
//!
//! Spec 1.0, read 2026-12-19: <https://jsoncanvas.org/spec/1.0/> and
//! <https://github.com/obsidianmd/jsoncanvas>. A canvas has `nodes` (bottom to top) and `edges`.
//! Every node has `id`, `type` (`text` | `file` | `link` | `group`), `x`, `y`, `width`, `height` and
//! an optional `color`; `text` has `text` (Markdown), `file` has `file` and an optional `subpath`
//! (`#heading` / `#^block`), `link` has `url`, `group` has optional `label`, `background` and
//! `backgroundStyle`. Edges have `id`, `fromNode`, `toNode`, optional `fromSide` / `toSide` (`top` |
//! `right` | `bottom` | `left`), `fromEnd` (default `none`) / `toEnd` (default `arrow`) (`none` |
//! `arrow`), `color` and `label`. A colour is a hex string or a preset `"1"`..`"6"` (red, orange,
//! yellow, green, cyan, purple).
//!
//! How each side maps (the Folio JSON is the old app's, see `folio_core::canvas`):
//! - `text` ↔ `text` node (Markdown as is). `link` ↔ `link` node (`url`). `group` ↔ `frame`
//!   (`label` in `text`; it holds the cards whose centre lies inside it).
//! - `file`: the caller resolves the path ([`Resolved`]): a note of the vault becomes a `page` card,
//!   a picture an `image` node, any other attachment a `file` card. A path nobody resolves becomes a
//!   `page` card without page, which says so (and keeps the path in `file`).
//! - Colours: a preset is stored as `colorPreset` plus its hex in `color` (so the old app still
//!   shows a colour); a hex stays in `color`.
//! - Sides and ends keep JSON Canvas' own key names on the Folio edge (`fromSide`, `toSide`,
//!   `fromEnd`, `toEnd`).
//! - Export: Folio shapes and embedded blocks become `text` nodes with their text (the layout stays),
//!   drawings with the pen or the highlighter have no JSON Canvas equivalent and are left out; both
//!   are counted in [`Exported`] so the caller can say so. Keys JSON Canvas does not define are kept
//!   on import (in the Folio node's unknown keys) and are not written on export.
//!
//! The importer (`import.rs`) calls [`from_json_canvas`] for each `.canvas` file and puts the
//! result in a `canvas` block of a page named after the file; the Markdown export (`export.rs`)
//! writes each canvas block as a `.canvas` next to its page with [`to_json_canvas`].

use folio_i18n::tr;
use anyhow::{Context, Result, bail};
use folio_core::canvas::{self as cv, CanvasData, ColorChoice, Edge, EdgeStyle, Node, NodeType, Rect, Side};
use serde_json::{Map, Value, json};

/// What a `file` node's path is in the notebook being imported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolved {
    /// A note: the page made from it.
    Page { id: String, title: String },
    /// An attachment stored in the notebook (`path` as image and file nodes store it).
    Attachment { path: String, name: String, size: Option<u64>, image: bool },
    /// Not in the vault.
    Missing,
}

/// A `.canvas` read as a Folio canvas.
#[derive(Clone, Debug, PartialEq)]
pub struct Imported {
    /// The `canvas` block's text.
    pub canvas: String,
    pub cards: usize,
    pub groups: usize,
    pub edges: usize,
    /// `file` paths that did not resolve.
    pub missing: Vec<String>,
}

/// A Folio canvas written as JSON Canvas.
#[derive(Clone, Debug, PartialEq)]
pub struct Exported {
    pub json: String,
    /// Shapes and embedded blocks written as text nodes.
    pub as_text: usize,
    /// Pen and highlighter strokes left out.
    pub strokes_left_out: usize,
}

fn num(o: &Map<String, Value>, k: &str) -> f64 {
    o.get(k).and_then(Value::as_f64).filter(|v| v.is_finite()).unwrap_or(0.)
}

fn st<'a>(o: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
    o.get(k).and_then(Value::as_str)
}

fn color_choice(c: &str) -> ColorChoice {
    match cv::preset(c.trim()) {
        Some(p) => ColorChoice::Preset(p.id),
        None => ColorChoice::Custom(c.trim().to_string()),
    }
}

const NODE_KEYS: &[&str] = &["id", "type", "x", "y", "width", "height", "color", "text", "file", "subpath", "url", "label"];
const EDGE_KEYS: &[&str] = &["id", "fromNode", "toNode", "fromSide", "toSide", "fromEnd", "toEnd", "color", "label"];

/// Read a `.canvas` file. `resolve_file` answers for each `file` node's path.
pub fn from_json_canvas(src: &str, resolve_file: &dyn Fn(&str) -> Resolved) -> Result<Imported> {
    let v: Value = serde_json::from_str(src).context(tr!("store-import-err-canvas-json"))?;
    let Some(o) = v.as_object() else { bail!("{}", tr!("store-import-err-canvas-object")) };
    let list = |k: &str| o.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
    let mut d = CanvasData::default();
    let mut missing = Vec::new();
    let (mut cards, mut groups) = (0, 0);
    for (i, raw) in list("nodes").iter().enumerate() {
        let Some(n) = raw.as_object() else { continue };
        let id = st(n, "id").map(str::to_string).unwrap_or_else(|| format!("jc-{i}"));
        let ty = st(n, "type").unwrap_or("text");
        let mut node = Node::new(id, NodeType::Text);
        node.x = num(n, "x");
        node.y = num(n, "y");
        node.width = num(n, "width").max(cv::edit::MIN_SIDE);
        node.height = num(n, "height").max(cv::edit::MIN_SIDE);
        // Keys the spec does not define (an app's own) ride along.
        node.extra = n.iter().filter(|(k, _)| !NODE_KEYS.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
        match ty {
            "text" => node.text = st(n, "text").unwrap_or("").to_string(),
            "link" => {
                node.ty = NodeType::Link;
                let url = st(n, "url").unwrap_or("").to_string();
                node.text = url.clone();
                node.set_ex("url", Some(url));
            }
            "group" => {
                node.ty = NodeType::Frame;
                node.text = st(n, "label").unwrap_or("").to_string();
                node.color = Some("#00000000".into());
                groups += 1;
            }
            "file" => {
                let path = st(n, "file").unwrap_or("").to_string();
                node.set_ex("subpath", st(n, "subpath").map(str::to_string));
                match resolve_file(&path) {
                    Resolved::Page { id, title } => {
                        node.ty = NodeType::Page;
                        node.text = title;
                        node.set_ex("pageId", Some(id));
                    }
                    Resolved::Attachment { path, image: true, .. } => {
                        node.ty = NodeType::Image;
                        node.image_url = Some(path);
                    }
                    Resolved::Attachment { path, name, size, image: false } => {
                        node.ty = NodeType::File;
                        node.text = name.clone();
                        node.set_ex("file", Some(path));
                        node.set_ex("fileName", Some(name));
                        if let Some(s) = size {
                            node.extra.insert("fileSize".into(), s.into());
                        }
                    }
                    Resolved::Missing => {
                        node.ty = NodeType::Page;
                        let stem = path.rsplit('/').next().unwrap_or(&path);
                        node.text = stem.strip_suffix(".md").unwrap_or(stem).to_string();
                        node.set_ex("file", Some(path.clone()));
                        missing.push(path);
                    }
                }
            }
            other => {
                // A type from a later spec: kept by name (Folio draws it as a card with its text).
                node.ty = NodeType::Other(other.to_string());
                node.text = st(n, "text").or(st(n, "label")).unwrap_or("").to_string();
                for k in ["text", "file", "url", "label", "subpath"] {
                    if let Some(v) = n.get(k) {
                        node.extra.insert(k.into(), v.clone());
                    }
                }
            }
        }
        if node.ty != NodeType::Frame {
            cards += 1;
        }
        if let Some(c) = st(n, "color").filter(|c| !c.trim().is_empty()) {
            let keep = node.color.clone();
            node.set_color_choice(&color_choice(c));
            if node.ty == NodeType::Frame && node.color.is_none() {
                node.color = keep;
            }
        }
        d.nodes.push(node);
    }
    // Groups hold the cards whose centre is inside them (the smallest group wins), as Obsidian moves them.
    let frames: Vec<(usize, Rect)> = d.nodes.iter().enumerate().filter(|(_, n)| n.ty == NodeType::Frame).map(|(i, n)| (i, n.rect())).collect();
    let mut kids: Vec<Vec<String>> = vec![Vec::new(); d.nodes.len()];
    for n in d.nodes.iter() {
        let c = n.rect().center();
        let best = frames
            .iter()
            .filter(|(fi, r)| d.nodes[*fi].id != n.id && r.contains(c) && (n.ty != NodeType::Frame || r.w * r.h > n.width * n.height))
            .min_by(|a, b| (a.1.w * a.1.h).total_cmp(&(b.1.w * b.1.h)));
        if let Some((fi, _)) = best {
            kids[*fi].push(n.id.clone());
        }
    }
    for (i, k) in kids.into_iter().enumerate() {
        d.nodes[i].frame_child_ids = k;
    }
    let ids: std::collections::HashSet<String> = d.nodes.iter().map(|n| n.id.clone()).collect();
    for (i, raw) in list("edges").iter().enumerate() {
        let Some(e) = raw.as_object() else { continue };
        let (Some(from), Some(to)) = (st(e, "fromNode"), st(e, "toNode")) else { continue };
        if !ids.contains(from) || !ids.contains(to) {
            continue;
        }
        let mut edge = Edge::new(st(e, "id").map(str::to_string).unwrap_or_else(|| format!("jce-{i}")), from, to, EdgeStyle::Arrow);
        edge.extra = e.iter().filter(|(k, _)| !EDGE_KEYS.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
        edge.set_sides(st(e, "fromSide").and_then(Side::parse), st(e, "toSide").and_then(Side::parse));
        edge.set_arrows(st(e, "fromEnd") == Some("arrow"), st(e, "toEnd").unwrap_or("arrow") == "arrow");
        edge.label = st(e, "label").unwrap_or("").to_string();
        if let Some(c) = st(e, "color").filter(|c| !c.trim().is_empty()) {
            edge.set_color_choice(&color_choice(c));
        }
        d.edges.push(edge);
    }
    let edges = d.edges.len();
    Ok(Imported { canvas: d.encode(), cards, groups, edges, missing })
}

const FOLIO_EXPORT: &str = "folioExport";

/// A `.canvas` written by a Folio export (its page's Markdown carries the canvas whole).
pub fn is_folio_export(src: &str) -> bool {
    serde_json::from_str::<Value>(src).ok().and_then(|v| v.get(FOLIO_EXPORT).and_then(Value::as_bool)) == Some(true)
}

/// Write a Folio canvas as JSON Canvas. `file_of` gives the vault path of a page card (its `.md`)
/// or of an image or file node; `None` falls back to the page's title + `.md`, or the stored path.
pub fn to_json_canvas(folio: &str, file_of: &dyn Fn(&Node) -> Option<String>) -> Result<Exported> {
    let d = CanvasData::parse(folio).map_err(|e| anyhow::anyhow!("{}", tr!("store-import-err-canvas-unreadable", error = e.to_string())))?;
    let mut nodes = Vec::new();
    let mut as_text = 0;
    let int = |v: f64| Value::from(v.round() as i64);
    // Groups first: JSON Canvas draws in order and a group must stay behind its cards.
    let mut order: Vec<&Node> = d.nodes.iter().filter(|n| n.ty == NodeType::Frame).collect();
    order.extend(d.nodes.iter().filter(|n| n.ty != NodeType::Frame));
    for n in order.into_iter().filter(|n| n.visible) {
        let mut o = Map::new();
        o.insert("id".into(), n.id.clone().into());
        let (ty, extra): (&str, Vec<(&str, Value)>) = match &n.ty {
            NodeType::Frame => ("group", if n.text.trim().is_empty() { vec![] } else { vec![("label", n.text.trim().into())] }),
            NodeType::Link => ("link", vec![("url", n.url().unwrap_or(&n.text).into())]),
            NodeType::Page => {
                let path = file_of(n).or_else(|| n.ex("file").map(str::to_string)).unwrap_or_else(|| format!("{}.md", if n.text.trim().is_empty() { tr!("common-untitled") } else { n.text.trim().to_string() }));
                let mut v = vec![("file", path.into())];
                if let Some(sp) = n.ex("subpath") {
                    v.push(("subpath", sp.into()));
                }
                ("file", v)
            }
            NodeType::File | NodeType::Image => {
                let stored = if n.ty == NodeType::Image { n.image_url.clone() } else { n.ex("file").map(str::to_string) };
                ("file", vec![("file", file_of(n).or(stored).unwrap_or_default().into())])
            }
            NodeType::Text => ("text", vec![("text", n.text.clone().into())]),
            NodeType::FolioBlock => {
                as_text += 1;
                let t = n.shown_text();
                let t = match n.folio_block_type.as_deref() {
                    Some("todo" | "task") => format!("- [{}] {t}", if n.folio_block_checked == Some(true) { "x" } else { " " }),
                    Some("bullet") => format!("- {t}"),
                    Some("h1") => format!("# {t}"),
                    Some("h2") => format!("## {t}"),
                    Some("h3") => format!("### {t}"),
                    _ => t.to_string(),
                };
                ("text", vec![("text", t.into())])
            }
            NodeType::Shape | NodeType::Other(_) => {
                as_text += 1;
                ("text", vec![("text", n.shown_text().into())])
            }
        };
        o.insert("type".into(), ty.into());
        o.insert("x".into(), int(n.x));
        o.insert("y".into(), int(n.y));
        o.insert("width".into(), int(n.width));
        o.insert("height".into(), int(n.height));
        for (k, v) in extra {
            o.insert(k.into(), v);
        }
        let color = n.preset().map(|p| p.id.to_string()).or_else(|| n.color.clone().filter(|c| !(n.ty == NodeType::Frame && c == "#00000000")));
        if let Some(c) = color {
            o.insert("color".into(), c.into());
        }
        nodes.push(Value::Object(o));
    }
    let shown: std::collections::HashSet<&str> = d.nodes.iter().filter(|n| n.visible).map(|n| n.id.as_str()).collect();
    let edges: Vec<Value> = d
        .edges
        .iter()
        .filter(|e| shown.contains(e.from_node_id.as_str()) && shown.contains(e.to_node_id.as_str()))
        .map(|e| {
            let mut o = Map::new();
            o.insert("id".into(), e.id.clone().into());
            o.insert("fromNode".into(), e.from_node_id.clone().into());
            if let Some(s) = e.from_side() {
                o.insert("fromSide".into(), s.name().into());
            }
            o.insert("toNode".into(), e.to_node_id.clone().into());
            if let Some(s) = e.to_side() {
                o.insert("toSide".into(), s.name().into());
            }
            let (start, end) = e.arrows();
            if start {
                o.insert("fromEnd".into(), "arrow".into());
            }
            if !end {
                o.insert("toEnd".into(), "none".into());
            }
            if let Some(c) = e.preset().map(|p| p.id.to_string()).or_else(|| e.color.clone()) {
                o.insert("color".into(), c.into());
            }
            if !e.label.trim().is_empty() {
                o.insert("label".into(), e.label.trim().into());
            }
            Value::Object(o)
        })
        .collect();
    // `folioExport`: a key JSON Canvas does not define (readers ignore it) that tells the importer
    // this file sits next to the Folio page that holds the canvas (see [`is_folio_export`]).
    let json = serde_json::to_string_pretty(&json!({ "nodes": nodes, "edges": edges, "folioExport": true }))?;
    Ok(Exported { json, as_text, strokes_left_out: d.strokes.len() })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Written by hand after the spec: every node type, sides, ends, colours, a group, labels.
    const CANVAS: &str = r###"{
  "nodes": [
    {"id":"g1","type":"group","x":0,"y":0,"width":600,"height":500,"label":"Interfaz","color":"4"},
    {"id":"t1","type":"text","x":20,"y":40,"width":240,"height":150,"text":"## Objetivo\n- [x] Iconos\nVer [[Reunión]]","color":"#FF8800"},
    {"id":"p1","type":"file","x":300,"y":40,"width":230,"height":250,"file":"Notas/Diseño del panel.md","subpath":"#Decisiones"},
    {"id":"f1","type":"file","x":20,"y":250,"width":240,"height":200,"file":"adjuntos/Guía.pdf"},
    {"id":"i1","type":"file","x":300,"y":320,"width":200,"height":120,"file":"adjuntos/foto.png","color":"6"},
    {"id":"m1","type":"file","x":700,"y":400,"width":200,"height":100,"file":"No existe.md"},
    {"id":"l1","type":"link","x":700,"y":40,"width":270,"height":220,"url":"https://jsoncanvas.org","color":"5","x-app":{"k":1}}
  ],
  "edges": [
    {"id":"e1","fromNode":"t1","fromSide":"right","toNode":"p1","toSide":"left","label":"detalle"},
    {"id":"e2","fromNode":"p1","toNode":"l1","fromEnd":"arrow","toEnd":"arrow","color":"5"},
    {"id":"e3","fromNode":"f1","toNode":"i1","toEnd":"none","color":"#123456"},
    {"id":"e4","fromNode":"f1","toNode":"nadie"}
  ]
}"###;

    fn resolve(p: &str) -> Resolved {
        match p {
            "Notas/Diseño del panel.md" => Resolved::Page { id: "page-1".into(), title: "Diseño del panel".into() },
            "adjuntos/Guía.pdf" => Resolved::Attachment { path: "attachments/ab.pdf".into(), name: "Guía.pdf".into(), size: Some(2048), image: false },
            "adjuntos/foto.png" => Resolved::Attachment { path: "attachments/cd.png".into(), name: "foto.png".into(), size: None, image: true },
            _ => Resolved::Missing,
        }
    }

    #[test]
    fn imports_every_node_type_side_end_colour_and_group() {
        let r = from_json_canvas(CANVAS, &resolve).unwrap();
        assert_eq!((r.cards, r.groups, r.edges), (6, 1, 3), "the edge to a missing node is dropped");
        assert_eq!(r.missing, ["No existe.md"]);
        let d = CanvasData::parse(&r.canvas).unwrap();
        let n = |id: &str| d.node(id).unwrap();
        assert_eq!(n("g1").ty, NodeType::Frame);
        assert_eq!(n("g1").text, "Interfaz");
        assert_eq!(n("g1").preset().unwrap().id, "4");
        let mut kids = n("g1").frame_child_ids.clone();
        kids.sort();
        assert_eq!(kids, ["f1", "i1", "p1", "t1"], "the group holds what lies inside it");
        assert_eq!(n("t1").text, "## Objetivo\n- [x] Iconos\nVer [[Reunión]]");
        assert_eq!((n("t1").color.as_deref(), n("t1").preset()), (Some("#FF8800"), None));
        assert_eq!((n("p1").ty.clone(), n("p1").page_id(), n("p1").text.as_str(), n("p1").ex("subpath")), (NodeType::Page, Some("page-1"), "Diseño del panel", Some("#Decisiones")));
        assert_eq!((n("f1").ty.clone(), n("f1").ex("file"), n("f1").ex("fileName")), (NodeType::File, Some("attachments/ab.pdf"), Some("Guía.pdf")));
        assert_eq!(n("f1").extra.get("fileSize"), Some(&Value::from(2048)));
        assert_eq!((n("i1").ty.clone(), n("i1").image_url.as_deref(), n("i1").preset().map(|p| p.name)), (NodeType::Image, Some("attachments/cd.png"), Some("Morado")));
        assert_eq!((n("m1").ty.clone(), n("m1").page_id(), n("m1").text.as_str()), (NodeType::Page, None, "No existe"));
        assert_eq!((n("l1").ty.clone(), n("l1").url()), (NodeType::Link, Some("https://jsoncanvas.org")));
        assert_eq!(n("l1").extra.get("x-app"), Some(&json!({"k":1})), "unknown keys are kept");
        let e = |id: &str| d.edges.iter().find(|e| e.id == id).unwrap();
        assert_eq!((e("e1").from_side(), e("e1").to_side(), e("e1").arrows(), e("e1").label.as_str()), (Some(Side::Right), Some(Side::Left), (false, true), "detalle"));
        assert_eq!((e("e2").from_side(), e("e2").arrows(), e("e2").preset().unwrap().id), (None, (true, true), "5"));
        assert_eq!((e("e3").arrows(), e("e3").color.as_deref()), ((false, false), Some("#123456")));
    }

    #[test]
    fn exports_back_and_round_trips() {
        let r = from_json_canvas(CANVAS, &resolve).unwrap();
        let mut d = CanvasData::parse(&r.canvas).unwrap();
        // Things JSON Canvas lacks.
        let mut s = Node::new("s1", NodeType::Shape);
        s.text = "Decidir".into();
        d.nodes.push(s);
        d.strokes.push(cv::Stroke { id: "k".into(), points: vec![cv::Pt { x: 0., y: 0. }], color: "#000000".into(), stroke_width: 2., kind: cv::StrokeKind::Ink, pressures: None, extra: Default::default() });
        let back = |n: &Node| match n.id.as_str() {
            "p1" => Some("Notas/Diseño del panel.md".to_string()),
            "f1" => Some("adjuntos/Guía.pdf".to_string()),
            "i1" => Some("adjuntos/foto.png".to_string()),
            _ => None,
        };
        let x = to_json_canvas(&d.encode(), &back).unwrap();
        assert_eq!((x.as_text, x.strokes_left_out), (1, 1));
        let v: Value = serde_json::from_str(&x.json).unwrap();
        let nodes = v["nodes"].as_array().unwrap();
        assert_eq!(nodes[0]["type"], "group", "groups first, behind their cards");
        assert_eq!(nodes[0]["label"], "Interfaz");
        assert_eq!(nodes[0]["color"], "4");
        let by = |id: &str| nodes.iter().find(|n| n["id"] == id).unwrap().clone();
        assert_eq!(by("p1")["file"], "Notas/Diseño del panel.md");
        assert_eq!(by("p1")["subpath"], "#Decisiones");
        assert_eq!(by("m1")["file"], "No existe.md");
        assert_eq!(by("l1")["url"], "https://jsoncanvas.org");
        assert_eq!(by("l1")["color"], "5");
        assert_eq!(by("t1")["color"], "#FF8800");
        assert_eq!(by("s1")["type"], "text");
        assert_eq!(by("s1")["text"], "Decidir");
        assert_eq!(by("t1")["x"], 20, "integers, as the spec asks");
        let edges = v["edges"].as_array().unwrap();
        assert_eq!(edges[0], json!({"id":"e1","fromNode":"t1","fromSide":"right","toNode":"p1","toSide":"left","label":"detalle"}));
        assert_eq!(edges[1], json!({"id":"e2","fromNode":"p1","toNode":"l1","fromEnd":"arrow","color":"5"}));
        assert_eq!(edges[2], json!({"id":"e3","fromNode":"f1","toNode":"i1","toEnd":"none","color":"#123456"}));
        // And in again: the same canvas.
        let again = from_json_canvas(&x.json, &resolve).unwrap();
        let d2 = CanvasData::parse(&again.canvas).unwrap();
        assert_eq!(d2.edges.len(), 3);
        assert_eq!(d2.node("p1").unwrap().page_id(), Some("page-1"));
        assert_eq!(d2.node("g1").unwrap().preset().unwrap().id, "4");
    }

    #[test]
    fn bad_files_are_errors() {
        assert!(from_json_canvas("hola", &resolve).is_err());
        assert!(from_json_canvas("[]", &resolve).is_err());
        let empty = from_json_canvas("{}", &resolve).unwrap();
        assert_eq!((empty.cards, empty.edges), (0, 0));
    }
}
