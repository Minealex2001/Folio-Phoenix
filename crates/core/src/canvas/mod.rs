//! The infinite canvas block (`canvas`): its data, read and written exactly as the old app did
//! (`lib/models/folio_canvas_data.dart`: the JSON lives in `block.text`), editing operations with
//! undo, geometry for hit tests, the four built-in templates and SVG export. Pure: no I/O, no UI.
//!
//! Compatibility rules (the old app's `toJson`/`fromJson`):
//! - Keys, names of the enums and which keys are left out when they hold the default are the
//!   old app's, in its order. Unknown keys (on the canvas and on every node, edge, stroke and
//!   group) are kept and written back. Unknown enum names are kept too (the old app read them as
//!   its default: `text`, `rectangle`, `arrow`, `ink`; so do we for drawing).
//! - Coordinates are canvas units. The view maps a canvas point `p` to the screen as
//!   `(p + viewport) * viewportScale`, which is how the old app stored its transform.

pub mod geom;
pub mod edit;
pub mod clip;
pub mod svg;
pub mod md;
mod templates;

pub use edit::{CanvasDoc, Handle, MAX_UNDO, resized};
pub use geom::{Camera, EdgePath, Rect, MAX_SCALE, MIN_SCALE};
pub use svg::{SvgStyle, to_svg};
pub use templates::{Template, template};

use folio_i18n::tr;
use serde_json::{Map, Number, Value};

/// What a node is.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum NodeType {
    #[default]
    Text,
    Shape,
    Image,
    FolioBlock,
    /// A group (the UI calls it «Grupo»; the old app's name is kept in the JSON).
    Frame,
    /// A page of the notebook shown live (`pageId`; `text` caches its title for the old app,
    /// which reads unknown types as text notes).
    Page,
    /// A web address with its cached preview (`url`, `linkTitle`, `linkDescription`, `linkImage`).
    Link,
    /// An attachment that is not a picture (`file`, `fileName`, `fileSize`).
    File,
    /// A name this version does not know (drawn as text, written back as it was).
    Other(String),
}

impl NodeType {
    pub fn name(&self) -> &str {
        match self {
            NodeType::Text => "text",
            NodeType::Shape => "shape",
            NodeType::Image => "image",
            NodeType::FolioBlock => "folioBlock",
            NodeType::Frame => "frame",
            NodeType::Page => "page",
            NodeType::Link => "link",
            NodeType::File => "file",
            NodeType::Other(s) => s,
        }
    }
    fn parse(s: &str) -> Self {
        match s {
            "text" => NodeType::Text,
            "shape" => NodeType::Shape,
            "image" => NodeType::Image,
            "folioBlock" => NodeType::FolioBlock,
            "frame" => NodeType::Frame,
            "page" => NodeType::Page,
            "link" => NodeType::Link,
            "file" => NodeType::File,
            o => NodeType::Other(o.to_string()),
        }
    }
}

/// The outline of a `shape` node.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum ShapeType {
    #[default]
    Rectangle,
    Ellipse,
    Diamond,
    Triangle,
    Other(String),
}

impl ShapeType {
    pub fn name(&self) -> &str {
        match self {
            ShapeType::Rectangle => "rectangle",
            ShapeType::Ellipse => "ellipse",
            ShapeType::Diamond => "diamond",
            ShapeType::Triangle => "triangle",
            ShapeType::Other(s) => s,
        }
    }
    fn parse(s: &str) -> Self {
        match s {
            "rectangle" => ShapeType::Rectangle,
            "ellipse" => ShapeType::Ellipse,
            "diamond" => ShapeType::Diamond,
            "triangle" => ShapeType::Triangle,
            o => ShapeType::Other(o.to_string()),
        }
    }
    /// Spanish name (menus).
    pub fn label(&self) -> &'static str {
        match self {
            ShapeType::Ellipse => folio_i18n::tr_static!("views-canvas-shape-ellipse"),
            ShapeType::Diamond => folio_i18n::tr_static!("views-canvas-shape-diamond"),
            ShapeType::Triangle => folio_i18n::tr_static!("views-canvas-shape-triangle"),
            _ => folio_i18n::tr_static!("views-canvas-shape-rectangle"),
        }
    }
}

/// How a connector is drawn.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum EdgeStyle {
    Straight,
    Curve,
    #[default]
    Arrow,
    Bezier,
    Other(String),
}

impl EdgeStyle {
    pub fn name(&self) -> &str {
        match self {
            EdgeStyle::Straight => "straight",
            EdgeStyle::Curve => "curve",
            EdgeStyle::Arrow => "arrow",
            EdgeStyle::Bezier => "bezier",
            EdgeStyle::Other(s) => s,
        }
    }
    fn parse(s: &str) -> Self {
        match s {
            "straight" => EdgeStyle::Straight,
            "curve" => EdgeStyle::Curve,
            "arrow" => EdgeStyle::Arrow,
            "bezier" => EdgeStyle::Bezier,
            o => EdgeStyle::Other(o.to_string()),
        }
    }
    pub fn label(&self) -> &'static str {
        match self {
            EdgeStyle::Straight => folio_i18n::tr_static!("views-canvas-edge-straight"),
            EdgeStyle::Curve => folio_i18n::tr_static!("views-canvas-edge-curve"),
            EdgeStyle::Bezier => folio_i18n::tr_static!("views-canvas-edge-bezier"),
            _ => folio_i18n::tr_static!("views-canvas-edge-arrow"),
        }
    }
    /// Every style but `straight` ends in an arrowhead (old app).
    pub fn has_arrow(&self) -> bool {
        !matches!(self, EdgeStyle::Straight)
    }
}

/// Pen or highlighter.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum StrokeKind {
    #[default]
    Ink,
    Highlighter,
    Other(String),
}

impl StrokeKind {
    pub fn name(&self) -> &str {
        match self {
            StrokeKind::Ink => "ink",
            StrokeKind::Highlighter => "highlighter",
            StrokeKind::Other(s) => s,
        }
    }
    fn parse(s: &str) -> Self {
        match s {
            "ink" => StrokeKind::Ink,
            "highlighter" => StrokeKind::Highlighter,
            o => StrokeKind::Other(o.to_string()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub id: String,
    pub name: Option<String>,
    pub child_node_ids: Vec<String>,
    pub extra: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: String,
    pub ty: NodeType,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub text: String,
    pub shape: ShapeType,
    /// `#RRGGBB` (or `#AARRGGBB`); `None`: the theme's colours.
    pub color: Option<String>,
    pub image_url: Option<String>,
    pub folio_block_type: Option<String>,
    pub folio_block_text: Option<String>,
    pub folio_block_checked: Option<bool>,
    pub folio_block_payload: Option<String>,
    pub visible: bool,
    pub locked: bool,
    /// Radians, standard mathematical sense (the old app's).
    pub rotation: f64,
    pub group_id: Option<String>,
    /// Nodes inside a frame.
    pub frame_child_ids: Vec<String>,
    pub extra: Map<String, Value>,
}

impl Node {
    /// A node of `ty` with the old app's defaults (200×120 at the origin).
    pub fn new(id: impl Into<String>, ty: NodeType) -> Self {
        Self {
            id: id.into(),
            ty,
            x: 0.,
            y: 0.,
            width: 200.,
            height: 120.,
            text: String::new(),
            shape: ShapeType::Rectangle,
            color: None,
            image_url: None,
            folio_block_type: None,
            folio_block_text: None,
            folio_block_checked: None,
            folio_block_payload: None,
            visible: true,
            locked: false,
            rotation: 0.,
            group_id: None,
            frame_child_ids: Vec::new(),
            extra: Map::new(),
        }
    }

    pub fn rect(&self) -> Rect {
        Rect::new(self.x, self.y, self.width, self.height)
    }

    /// The text shown in the node (an embedded block shows its own text).
    pub fn shown_text(&self) -> &str {
        match self.ty {
            NodeType::FolioBlock => self.folio_block_text.as_deref().unwrap_or(""),
            _ => &self.text,
        }
    }

    /// A string key kept in `extra` (the keys this version added: `pageId`, `url`, `colorPreset`…).
    /// Kept there, not in fields, so they are written back exactly where they were.
    pub fn ex(&self, k: &str) -> Option<&str> {
        self.extra.get(k).and_then(Value::as_str).filter(|v| !v.is_empty())
    }

    pub fn set_ex(&mut self, k: &str, v: Option<String>) {
        match v.filter(|v| !v.is_empty()) {
            Some(v) => {
                self.extra.insert(k.into(), v.into());
            }
            None => {
                self.extra.remove(k);
            }
        }
    }

    /// The JSON Canvas colour preset (`"1"`..`"6"`) of the node, if it has one.
    pub fn preset(&self) -> Option<&'static Preset> {
        preset(self.ex(PRESET_KEY)?)
    }

    /// Set a preset (`color` gets its hex so the old app shows a colour too) or a custom colour.
    pub fn set_color_choice(&mut self, c: &ColorChoice) {
        let (hex, p) = c.parts();
        self.color = hex;
        self.set_ex(PRESET_KEY, p);
    }

    pub fn page_id(&self) -> Option<&str> {
        self.ex("pageId")
    }
    pub fn url(&self) -> Option<&str> {
        self.ex("url")
    }

    /// What the card says, as plain text: Markdown without its marks for notes, the title of a
    /// page, the title and address of a link, the name of a file (search, SVG, plain text export).
    pub fn card_text(&self) -> String {
        match self.ty {
            NodeType::Text => md::plain(&self.text),
            NodeType::Link => [self.ex("linkTitle"), self.ex("linkDescription"), self.url()].into_iter().flatten().collect::<Vec<_>>().join("\n"),
            NodeType::File => self.ex("fileName").unwrap_or(&self.text).to_string(),
            _ => self.shown_text().to_string(),
        }
    }
}

/// Where the JSON Canvas preset of a node or edge is kept (next to `color`, which holds its hex).
pub const PRESET_KEY: &str = "colorPreset";

/// One of the six JSON Canvas colour presets (<https://jsoncanvas.org/spec/1.0/>, `canvasColor`:
/// "1" red, "2" orange, "3" yellow, "4" green, "5" cyan, "6" purple; the spec leaves the exact
/// colours to the app). `dark`/`light` are Folio's tones for each theme (mockup
/// `crates/ui/mockup/obsidian/lienzo.html`); `dark` is also what goes into `color`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub dark: &'static str,
    pub light: &'static str,
}

impl Preset {
    /// Name in the current language (`name` is the Spanish reference).
    pub fn label(&self) -> &'static str {
        match self.id {
            "1" => folio_i18n::tr_static!("views-canvas-color-1"),
            "2" => folio_i18n::tr_static!("views-canvas-color-2"),
            "3" => folio_i18n::tr_static!("views-canvas-color-3"),
            "4" => folio_i18n::tr_static!("views-canvas-color-4"),
            "5" => folio_i18n::tr_static!("views-canvas-color-5"),
            "6" => folio_i18n::tr_static!("views-canvas-color-6"),
            _ => self.name,
        }
    }
}

pub const PRESETS: [Preset; 6] = [
    Preset { id: "1", name: "Rojo", dark: "#E5735F", light: "#C4523E" },
    Preset { id: "2", name: "Naranja", dark: "#E0965A", light: "#C27531" },
    Preset { id: "3", name: "Amarillo", dark: "#D9C25B", light: "#A88E1F" },
    Preset { id: "4", name: "Verde", dark: "#8FBF6A", light: "#5F8F3B" },
    Preset { id: "5", name: "Cian", dark: "#5FB8C2", light: "#2F8A94" },
    Preset { id: "6", name: "Morado", dark: "#A98AD6", light: "#7A5BB0" },
];

pub fn preset(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.id == id)
}

/// A colour picked in the selection bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ColorChoice {
    /// The theme's.
    None,
    Preset(&'static str),
    /// `#RRGGBB`.
    Custom(String),
}

impl ColorChoice {
    /// `(color, colorPreset)` as stored.
    pub fn parts(&self) -> (Option<String>, Option<String>) {
        match self {
            ColorChoice::None => (None, None),
            ColorChoice::Preset(id) => (preset(id).map(|p| p.dark.to_string()), Some(id.to_string())),
            ColorChoice::Custom(h) => (Some(h.clone()), None),
        }
    }
}

/// A side of a card, where a connector leaves or arrives (JSON Canvas `fromSide`/`toSide`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

impl Side {
    pub const ALL: [Side; 4] = [Side::Top, Side::Right, Side::Bottom, Side::Left];
    pub fn name(self) -> &'static str {
        match self {
            Side::Top => "top",
            Side::Right => "right",
            Side::Bottom => "bottom",
            Side::Left => "left",
        }
    }
    pub fn parse(s: &str) -> Option<Side> {
        Side::ALL.into_iter().find(|x| x.name() == s)
    }
    /// Unit vector pointing out of the card (unrotated).
    pub fn normal(self) -> (f64, f64) {
        match self {
            Side::Top => (0., -1.),
            Side::Right => (1., 0.),
            Side::Bottom => (0., 1.),
            Side::Left => (-1., 0.),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pt {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub id: String,
    pub points: Vec<Pt>,
    pub color: String,
    pub stroke_width: f64,
    pub kind: StrokeKind,
    pub pressures: Option<Vec<f64>>,
    pub extra: Map<String, Value>,
}

impl Stroke {
    /// How wide it is at each of its points: a pen pressed harder leaves more. `None`: the same all along (no pen, or a
    /// highlighter).
    pub fn widths(&self) -> Option<Vec<f64>> {
        let p = self.pressures.as_ref().filter(|p| self.kind == StrokeKind::Ink && p.len() == self.points.len() && p.len() > 1)?;
        // In eighths, so that what is almost as wide is drawn at once.
        Some(p.iter().map(|v| self.stroke_width * (0.4 + (v.clamp(0., 1.) * 8.).round() / 8. * 1.2)).collect())
    }

    /// The pieces drawn with one width each, from the first point to the last. Each starts where the one before ends.
    pub fn runs(&self) -> Vec<(f64, &[Pt])> {
        let Some(w) = self.widths() else { return vec![(self.stroke_width, &self.points)] };
        let mut out = Vec::new();
        let mut from = 0;
        // The width of a piece between two points is that of the second.
        for i in 2..=w.len() {
            if i == w.len() || w[i] != w[i - 1] {
                out.push((w[i - 1], &self.points[from..i]));
                from = i - 1;
            }
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub id: String,
    pub from_node_id: String,
    pub to_node_id: String,
    pub label: String,
    pub style: EdgeStyle,
    pub color: Option<String>,
    pub cp1x: Option<f64>,
    pub cp1y: Option<f64>,
    pub cp2x: Option<f64>,
    pub cp2y: Option<f64>,
    pub extra: Map<String, Value>,
}

impl Edge {
    fn ex(&self, k: &str) -> Option<&str> {
        self.extra.get(k).and_then(Value::as_str)
    }
    fn set_ex(&mut self, k: &str, v: Option<&str>) {
        match v {
            Some(v) => {
                self.extra.insert(k.into(), v.into());
            }
            None => {
                self.extra.remove(k);
            }
        }
    }
    /// JSON Canvas `fromSide` (kept under the same name; `None`: today's behaviour, the line
    /// leaves the outline towards the other card).
    pub fn from_side(&self) -> Option<Side> {
        self.ex("fromSide").and_then(Side::parse)
    }
    pub fn to_side(&self) -> Option<Side> {
        self.ex("toSide").and_then(Side::parse)
    }
    pub fn set_sides(&mut self, from: Option<Side>, to: Option<Side>) {
        self.set_ex("fromSide", from.map(Side::name));
        self.set_ex("toSide", to.map(Side::name));
    }
    /// Arrowheads at (start, end). JSON Canvas `fromEnd` defaults to `none` and `toEnd` to
    /// `arrow`; without `toEnd` the old app's rule holds (every style but `straight` has one).
    pub fn arrows(&self) -> (bool, bool) {
        let start = self.ex("fromEnd") == Some("arrow");
        let end = match self.ex("toEnd") {
            Some(v) => v == "arrow",
            None => self.style.has_arrow(),
        };
        (start, end)
    }
    pub fn set_arrows(&mut self, start: bool, end: bool) {
        self.set_ex("fromEnd", start.then_some("arrow"));
        self.set_ex("toEnd", Some(if end { "arrow" } else { "none" }));
    }
    pub fn preset(&self) -> Option<&'static Preset> {
        preset(self.ex(PRESET_KEY)?)
    }
    pub fn set_color_choice(&mut self, c: &ColorChoice) {
        let (hex, p) = c.parts();
        self.color = hex;
        self.set_ex(PRESET_KEY, p.as_deref());
    }

    pub fn new(id: impl Into<String>, from: impl Into<String>, to: impl Into<String>, style: EdgeStyle) -> Self {
        Self {
            id: id.into(),
            from_node_id: from.into(),
            to_node_id: to.into(),
            label: String::new(),
            style,
            color: None,
            cp1x: None,
            cp1y: None,
            cp2x: None,
            cp2y: None,
            extra: Map::new(),
        }
    }
}

/// Everything in a canvas block.
#[derive(Clone, Debug, PartialEq)]
pub struct CanvasData {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub strokes: Vec<Stroke>,
    pub groups: Vec<Group>,
    pub viewport_x: f64,
    pub viewport_y: f64,
    pub viewport_scale: f64,
    pub collab_content_version: i64,
    pub extra: Map<String, Value>,
}

impl Default for CanvasData {
    fn default() -> Self {
        Self {
            nodes: Vec::new(),
            edges: Vec::new(),
            strokes: Vec::new(),
            groups: Vec::new(),
            viewport_x: 0.,
            viewport_y: 0.,
            viewport_scale: 1.,
            collab_content_version: 0,
            extra: Map::new(),
        }
    }
}

/// The canvas text could not be read (it is left as it is, never overwritten).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError(pub String);

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A fresh id for a node, edge, stroke or group (the old app used UUID v4 too).
pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

// ------------------------------------------------------------------ JSON helpers

fn num(v: f64) -> Value {
    let v = if v.is_finite() { v } else { 0. };
    Number::from_f64(v).map(Value::Number).unwrap_or(Value::from(0))
}

fn f(o: &Map<String, Value>, k: &str) -> Option<f64> {
    o.get(k).and_then(Value::as_f64).filter(|v| v.is_finite())
}

fn s(o: &Map<String, Value>, k: &str) -> Option<String> {
    o.get(k).and_then(Value::as_str).map(str::to_string)
}

fn b(o: &Map<String, Value>, k: &str) -> Option<bool> {
    o.get(k).and_then(Value::as_bool)
}

fn strs(o: &Map<String, Value>, k: &str) -> Vec<String> {
    o.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

fn rest(o: &Map<String, Value>, known: &[&str]) -> Map<String, Value> {
    o.iter().filter(|(k, _)| !known.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect()
}

fn obj(v: &Value) -> Result<&Map<String, Value>, ParseError> {
    v.as_object().ok_or_else(|| ParseError(tr!("views-canvas-parse-object")))
}

fn arr<'a>(o: &'a Map<String, Value>, k: &str) -> &'a [Value] {
    o.get(k).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
}

const GROUP_KEYS: &[&str] = &["id", "name", "childNodeIds"];
const NODE_KEYS: &[&str] = &[
    "id", "type", "x", "y", "width", "height", "text", "shapeType", "color", "imageUrl", "folioBlockType", "folioBlockText", "folioBlockChecked",
    "folioBlockPayload", "visible", "locked", "rotation", "groupId", "frameChildIds",
];
const STROKE_KEYS: &[&str] = &["id", "points", "color", "strokeWidth", "kind", "pressures"];
const EDGE_KEYS: &[&str] = &["id", "fromNodeId", "toNodeId", "label", "style", "color", "cp1x", "cp1y", "cp2x", "cp2y"];
const DATA_KEYS: &[&str] = &["nodes", "edges", "strokes", "groups", "viewportX", "viewportY", "viewportScale", "collabContentVersion"];

impl Group {
    fn from_json(v: &Value) -> Result<Self, ParseError> {
        let o = obj(v)?;
        Ok(Self { id: s(o, "id").unwrap_or_else(new_id), name: s(o, "name"), child_node_ids: strs(o, "childNodeIds"), extra: rest(o, GROUP_KEYS) })
    }
    fn to_json(&self) -> Value {
        let mut o = Map::new();
        o.insert("id".into(), self.id.clone().into());
        if let Some(n) = self.name.as_ref().filter(|n| !n.is_empty()) {
            o.insert("name".into(), n.clone().into());
        }
        o.insert("childNodeIds".into(), self.child_node_ids.clone().into());
        o.extend(self.extra.clone());
        Value::Object(o)
    }
}

impl Node {
    fn from_json(v: &Value) -> Result<Self, ParseError> {
        let o = obj(v)?;
        Ok(Self {
            id: s(o, "id").unwrap_or_else(new_id),
            ty: NodeType::parse(o.get("type").and_then(Value::as_str).unwrap_or("text")),
            x: f(o, "x").unwrap_or(0.),
            y: f(o, "y").unwrap_or(0.),
            width: f(o, "width").unwrap_or(200.),
            height: f(o, "height").unwrap_or(120.),
            text: s(o, "text").unwrap_or_default(),
            shape: ShapeType::parse(o.get("shapeType").and_then(Value::as_str).unwrap_or("rectangle")),
            color: s(o, "color"),
            image_url: s(o, "imageUrl"),
            folio_block_type: s(o, "folioBlockType"),
            folio_block_text: s(o, "folioBlockText"),
            folio_block_checked: b(o, "folioBlockChecked"),
            folio_block_payload: s(o, "folioBlockPayload"),
            visible: b(o, "visible").unwrap_or(true),
            locked: b(o, "locked").unwrap_or(false),
            rotation: f(o, "rotation").unwrap_or(0.),
            group_id: s(o, "groupId"),
            frame_child_ids: strs(o, "frameChildIds"),
            extra: rest(o, NODE_KEYS),
        })
    }
    fn to_json(&self) -> Value {
        let mut o = Map::new();
        o.insert("id".into(), self.id.clone().into());
        o.insert("type".into(), self.ty.name().into());
        o.insert("x".into(), num(self.x));
        o.insert("y".into(), num(self.y));
        o.insert("width".into(), num(self.width));
        o.insert("height".into(), num(self.height));
        if !self.text.is_empty() {
            o.insert("text".into(), self.text.clone().into());
        }
        o.insert("shapeType".into(), self.shape.name().into());
        let mut opt = |k: &str, v: &Option<String>| {
            if let Some(v) = v {
                o.insert(k.into(), v.clone().into());
            }
        };
        opt("color", &self.color);
        opt("imageUrl", &self.image_url);
        opt("folioBlockType", &self.folio_block_type);
        opt("folioBlockText", &self.folio_block_text);
        if let Some(c) = self.folio_block_checked {
            o.insert("folioBlockChecked".into(), c.into());
        }
        if let Some(p) = self.folio_block_payload.as_ref().filter(|p| !p.is_empty()) {
            o.insert("folioBlockPayload".into(), p.clone().into());
        }
        if !self.visible {
            o.insert("visible".into(), false.into());
        }
        if self.locked {
            o.insert("locked".into(), true.into());
        }
        if self.rotation != 0. {
            o.insert("rotation".into(), num(self.rotation));
        }
        if let Some(g) = &self.group_id {
            o.insert("groupId".into(), g.clone().into());
        }
        if !self.frame_child_ids.is_empty() {
            o.insert("frameChildIds".into(), self.frame_child_ids.clone().into());
        }
        o.extend(self.extra.clone());
        Value::Object(o)
    }
}

impl Stroke {
    fn from_json(v: &Value) -> Result<Self, ParseError> {
        let o = obj(v)?;
        let points = arr(o, "points")
            .iter()
            .filter_map(|p| {
                let p = p.as_object()?;
                Some(Pt { x: f(p, "x")?, y: f(p, "y")? })
            })
            .collect();
        Ok(Self {
            id: s(o, "id").unwrap_or_else(new_id),
            points,
            color: s(o, "color").unwrap_or_else(|| "#000000".into()),
            stroke_width: f(o, "strokeWidth").unwrap_or(2.),
            kind: StrokeKind::parse(o.get("kind").and_then(Value::as_str).unwrap_or("ink")),
            pressures: o.get("pressures").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_f64).collect()),
            extra: rest(o, STROKE_KEYS),
        })
    }
    fn to_json(&self) -> Value {
        let mut o = Map::new();
        o.insert("id".into(), self.id.clone().into());
        let pts: Vec<Value> = self
            .points
            .iter()
            .map(|p| {
                let mut m = Map::new();
                m.insert("x".into(), num(p.x));
                m.insert("y".into(), num(p.y));
                Value::Object(m)
            })
            .collect();
        o.insert("points".into(), Value::Array(pts));
        o.insert("color".into(), self.color.clone().into());
        o.insert("strokeWidth".into(), num(self.stroke_width));
        o.insert("kind".into(), self.kind.name().into());
        if let Some(p) = self.pressures.as_ref().filter(|p| !p.is_empty()) {
            o.insert("pressures".into(), Value::Array(p.iter().map(|v| num(*v)).collect()));
        }
        o.extend(self.extra.clone());
        Value::Object(o)
    }

    /// Bounding box of the points, grown by half the width.
    pub fn bounds(&self) -> Option<Rect> {
        let r = Rect::around(self.points.iter().map(|p| (p.x, p.y)))?;
        Some(r.inflate(self.stroke_width / 2. + 1.))
    }
}

impl Edge {
    fn from_json(v: &Value) -> Result<Self, ParseError> {
        let o = obj(v)?;
        let from = s(o, "fromNodeId").ok_or_else(|| ParseError(tr!("views-canvas-parse-edge-from")))?;
        let to = s(o, "toNodeId").ok_or_else(|| ParseError(tr!("views-canvas-parse-edge-to")))?;
        Ok(Self {
            id: s(o, "id").unwrap_or_else(new_id),
            from_node_id: from,
            to_node_id: to,
            label: s(o, "label").unwrap_or_default(),
            style: EdgeStyle::parse(o.get("style").and_then(Value::as_str).unwrap_or("arrow")),
            color: s(o, "color"),
            cp1x: f(o, "cp1x"),
            cp1y: f(o, "cp1y"),
            cp2x: f(o, "cp2x"),
            cp2y: f(o, "cp2y"),
            extra: rest(o, EDGE_KEYS),
        })
    }
    fn to_json(&self) -> Value {
        let mut o = Map::new();
        o.insert("id".into(), self.id.clone().into());
        o.insert("fromNodeId".into(), self.from_node_id.clone().into());
        o.insert("toNodeId".into(), self.to_node_id.clone().into());
        if !self.label.is_empty() {
            o.insert("label".into(), self.label.clone().into());
        }
        o.insert("style".into(), self.style.name().into());
        if let Some(c) = &self.color {
            o.insert("color".into(), c.clone().into());
        }
        for (k, v) in [("cp1x", self.cp1x), ("cp1y", self.cp1y), ("cp2x", self.cp2x), ("cp2y", self.cp2y)] {
            if let Some(v) = v {
                o.insert(k.into(), num(v));
            }
        }
        o.extend(self.extra.clone());
        Value::Object(o)
    }
}

impl CanvasData {
    /// Read a canvas block's text. Empty text is an empty canvas; anything that is not the
    /// old app's JSON is an error (and must not be overwritten).
    pub fn parse(text: &str) -> Result<Self, ParseError> {
        if text.trim().is_empty() {
            return Ok(Self::default());
        }
        let v: Value = serde_json::from_str(text).map_err(|e| ParseError(tr!("views-canvas-parse-json", error = e.to_string())))?;
        let o = obj(&v)?;
        let list = |k: &str| -> Result<&[Value], ParseError> {
            match o.get(k) {
                None | Some(Value::Null) => Ok(&[]),
                Some(Value::Array(a)) => Ok(a.as_slice()),
                Some(_) => Err(ParseError(tr!("views-canvas-parse-list", key = k))),
            }
        };
        Ok(Self {
            nodes: list("nodes")?.iter().map(Node::from_json).collect::<Result<_, _>>()?,
            edges: list("edges")?.iter().map(Edge::from_json).collect::<Result<_, _>>()?,
            strokes: list("strokes")?.iter().map(Stroke::from_json).collect::<Result<_, _>>()?,
            groups: list("groups")?.iter().map(Group::from_json).collect::<Result<_, _>>()?,
            viewport_x: f(o, "viewportX").unwrap_or(0.),
            viewport_y: f(o, "viewportY").unwrap_or(0.),
            viewport_scale: f(o, "viewportScale").filter(|s| *s > 0.).unwrap_or(1.),
            collab_content_version: o.get("collabContentVersion").and_then(Value::as_f64).map(|v| v as i64).unwrap_or(0),
            extra: rest(o, DATA_KEYS),
        })
    }

    /// The JSON the old app writes (`FolioCanvasData.encode`).
    pub fn encode(&self) -> String {
        let mut o = Map::new();
        o.insert("nodes".into(), Value::Array(self.nodes.iter().map(Node::to_json).collect()));
        o.insert("edges".into(), Value::Array(self.edges.iter().map(Edge::to_json).collect()));
        o.insert("strokes".into(), Value::Array(self.strokes.iter().map(Stroke::to_json).collect()));
        if !self.groups.is_empty() {
            o.insert("groups".into(), Value::Array(self.groups.iter().map(Group::to_json).collect()));
        }
        o.insert("viewportX".into(), num(self.viewport_x));
        o.insert("viewportY".into(), num(self.viewport_y));
        o.insert("viewportScale".into(), num(self.viewport_scale));
        if self.collab_content_version != 0 {
            o.insert("collabContentVersion".into(), Value::from(self.collab_content_version));
        }
        o.extend(self.extra.clone());
        Value::Object(o).to_string()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty() && self.strokes.is_empty()
    }

    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    pub fn node_mut(&mut self, id: &str) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }

    pub fn node_ix(&self, id: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.id == id)
    }

    /// Bounds of everything visible (nodes, strokes and bezier handles), if anything.
    pub fn content_bounds(&self) -> Option<Rect> {
        let mut r: Option<Rect> = None;
        let mut add = |x: Rect| r = Some(r.map_or(x, |r| r.union(&x)));
        for n in self.nodes.iter().filter(|n| n.visible) {
            add(geom::node_aabb(n));
        }
        for s in &self.strokes {
            if let Some(b) = s.bounds() {
                add(b);
            }
        }
        r
    }

    /// The text of every node and connector label, one per line (search, plain text export).
    pub fn plain_text(&self) -> String {
        let mut out: Vec<&str> = Vec::new();
        let texts: Vec<String> = self.nodes.iter().map(Node::card_text).collect();
        for t in &texts {
            let t = t.trim();
            if !t.is_empty() {
                out.push(t);
            }
        }
        for e in &self.edges {
            let t = e.label.trim();
            if !t.is_empty() {
                out.push(t);
            }
        }
        out.join("\n")
    }

    /// Nodes whose text (or connector labels) contain `query`, ignoring case.
    pub fn search(&self, query: &str) -> Vec<String> {
        let q = fold(query.trim());
        if q.is_empty() {
            return Vec::new();
        }
        let mut hits: Vec<String> = self.nodes.iter().filter(|n| n.visible && (fold(&n.card_text()).contains(&q) || fold(n.shown_text()).contains(&q))).map(|n| n.id.clone()).collect();
        for e in self.edges.iter().filter(|e| fold(&e.label).contains(&q)) {
            for id in [&e.from_node_id, &e.to_node_id] {
                if !hits.contains(id) {
                    hits.push(id.clone());
                }
            }
        }
        hits
    }

    /// One line describing the canvas ("3 notas, 2 conectores, 1 trazo").
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if !self.nodes.is_empty() {
            parts.push(folio_i18n::tr!("views-canvas-summary-nodes", count = self.nodes.len()));
        }
        if !self.edges.is_empty() {
            parts.push(folio_i18n::tr!("views-canvas-summary-edges", count = self.edges.len()));
        }
        if !self.strokes.is_empty() {
            parts.push(folio_i18n::tr!("views-canvas-summary-strokes", count = self.strokes.len()));
        }
        if parts.is_empty() { folio_i18n::tr!("views-canvas-summary-empty") } else { parts.join(", ") }
    }
}

/// Lowercase without the common Spanish accents (search).
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            c => c,
        })
        .collect()
}

/// `#RRGGBB` / `#AARRGGBB` (the old app's colour strings) as `(r, g, b, a)` in 0..=1.
pub fn parse_hex(hex: &str) -> Option<(f32, f32, f32, f32)> {
    let h = hex.trim().trim_start_matches('#');
    let v = u32::from_str_radix(h, 16).ok()?;
    let (a, rgb) = match h.len() {
        6 => (255, v),
        8 => (v >> 24, v & 0x00FF_FFFF),
        _ => return None,
    };
    let c = |s: u32| ((rgb >> s) & 0xFF) as f32 / 255.;
    Some((c(16), c(8), c(0), a as f32 / 255.))
}

/// `#RRGGBB` of 0..=1 components.
pub fn to_hex(r: f32, g: f32, b: f32) -> String {
    let c = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    format!("#{:02X}{:02X}{:02X}", c(r), c(g), c(b))
}

/// Relative luminance (WCAG) of 0..=1 sRGB components.
pub fn luminance(r: f32, g: f32, b: f32) -> f32 {
    let l = |c: f32| if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    0.2126 * l(r) + 0.7152 * l(g) + 0.0722 * l(b)
}

/// Is dark text the readable one on this background? (the old app's `canvasTextOnBackground`:
/// dark on light or nearly transparent fills).
pub fn dark_text_on(r: f32, g: f32, b: f32, a: f32) -> bool {
    a < 0.12 || luminance(r, g, b) > 0.42
}

#[cfg(test)]
mod tests;
