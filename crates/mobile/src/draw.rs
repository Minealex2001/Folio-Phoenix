//! A canvas on the phone: seen whole, and drawn on with a finger or a pen.

use anyhow::{Context as _, Result as Res, ensure};
use folio_core::Block;
use folio_core::canvas::{self as cv, CanvasData, CanvasDoc, ColorChoice, EdgeStyle, Node, NodeType, Pt, ShapeType, Stroke, StrokeKind, geom};
use folio_store::attachments::attachment_hash_from_path;
use folio_store::{BlockPatch, Store};
use folio_web::preview;
use serde_json::Value;

use crate::Result;
use crate::notebook::Notebook;
use crate::put::ending;

/// A canvas as it is drawn, in its own units.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Board {
    pub frames: Vec<BoardNode>,
    pub inks: Vec<Ink>,
    pub lines: Vec<BoardLine>,
    pub nodes: Vec<BoardNode>,
    /// Left, top, right and bottom of what it has; empty: nothing.
    pub around: Vec<f32>,
    /// It is the whole page when the page opens.
    pub whole: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BoardNode {
    pub id: String,
    /// `text`, `shape`, `image`, `frame`, `page`, `link`, `file`…
    pub kind: String,
    /// What is written in it, with its marks; `None`: it has no words of its own.
    pub words: Option<String>,
    pub locked: bool,
    /// The page it shows.
    pub page: Option<String>,
    pub url: Option<String>,
    /// `rectangle`, `ellipse`, `diamond` or `triangle`.
    pub look: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// Degrees, clockwise.
    pub turned: f32,
    /// Those of a group are chosen together.
    pub group: Option<String>,
    pub text: String,
    /// `#RRGGBB`, on dark and on light.
    pub dark: Option<String>,
    pub light: Option<String>,
    /// The attachment it shows.
    pub picture: Option<String>,
    /// The attachment a file card opens, and its name.
    pub file: Option<String>,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BoardLine {
    pub id: String,
    /// The cards it joins.
    pub from: String,
    pub to: String,
    /// x and y, one after another.
    pub points: Vec<f32>,
    pub from_arrow: bool,
    pub to_arrow: bool,
    pub label: String,
    /// `straight`, `curve`, `arrow` or `bezier`.
    pub style: String,
    pub color: Option<String>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Ink {
    pub id: String,
    pub points: Vec<f32>,
    /// One for each point, or a single one.
    pub widths: Vec<f32>,
    pub color: String,
    pub marker: bool,
}

fn node(n: &cv::Node) -> BoardNode {
    BoardNode {
        id: n.id.clone(),
        kind: n.ty.name().into(),
        words: matches!(n.ty, NodeType::Text | NodeType::Shape | NodeType::Frame).then(|| n.text.clone()),
        locked: n.locked,
        page: n.page_id().map(str::to_string),
        url: n.url().map(str::to_string),
        look: match n.ty {
            NodeType::Shape => match n.shape {
                ShapeType::Ellipse => "ellipse",
                ShapeType::Diamond => "diamond",
                ShapeType::Triangle => "triangle",
                _ => "rectangle",
            },
            _ => "rectangle",
        }
        .into(),
        x: n.x as f32,
        y: n.y as f32,
        width: n.width as f32,
        height: n.height as f32,
        turned: n.rotation.to_degrees() as f32,
        group: n.group_id.clone(),
        text: if n.ty == NodeType::File { file_words(n) } else { n.card_text() },
        dark: n.preset().map(|p| p.dark.to_string()).or_else(|| n.color.clone()),
        light: n.preset().map(|p| p.light.to_string()).or_else(|| n.color.clone()),
        picture: match n.ty {
            NodeType::Image => n.image_url.as_deref(),
            NodeType::Link => n.ex("linkImage"),
            _ => None,
        }
        .and_then(attachment_hash_from_path),
        file: (n.ty == NodeType::File).then(|| n.ex("file").and_then(attachment_hash_from_path)).flatten(),
        name: if n.ty == NodeType::File { n.card_text() } else { String::new() },
    }
}

/// «Informe.pdf», and under it «PDF · 1,2 MB».
fn file_words(n: &cv::Node) -> String {
    let name = n.card_text();
    let end = name.rsplit_once('.').map(|(_, e)| e.to_uppercase()).filter(|e| e.len() <= 5);
    let size = n.extra.get("fileSize").and_then(Value::as_u64).map(|b| match b {
        b if b < 1024 => folio_i18n::tr!("common-size-bytes", n = b),
        b if b < 1024 * 1024 => folio_i18n::tr!("common-size-kb", n = format!("{:.0}", b as f64 / 1024.)),
        b => folio_i18n::tr!("common-size-mb", n = folio_i18n::decimal(b as f64 / 1024. / 1024., 1)),
    });
    let more = [end, size].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    if more.is_empty() { name } else { format!("{name}\n{more}") }
}

/// What is taken from a canvas, to be put in another one.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Taken {
    /// How it reads outside of Folio.
    pub text: String,
    pub clip: String,
}

/// Whether `text` is something taken from a canvas.
#[uniffi::export]
pub fn canvas_taken(text: String) -> bool {
    cv::clip::decode(&text).is_some()
}

/// An address as somebody types it: `ejemplo.org` too. `None`: it is not one.
#[uniffi::export]
pub fn canvas_address(text: String) -> Option<String> {
    let t = text.trim();
    let other = t.contains("://") && !t.starts_with("http://") && !t.starts_with("https://");
    if t.is_empty() || t.contains(char::is_whitespace) || other {
        return None;
    }
    let u = if t.contains("://") { t.to_string() } else { format!("https://{t}") };
    (u.contains('.') && preview::is_http_url(&u)).then_some(u)
}

fn flat<'a>(l: impl Iterator<Item = (f64, f64)> + 'a) -> Vec<f32> {
    l.flat_map(|(x, y)| [x as f32, y as f32]).collect()
}

pub(crate) fn look(d: &CanvasData) -> Board {
    let seen = |frame: bool| d.nodes.iter().filter(move |n| n.visible && (n.ty == NodeType::Frame) == frame).map(node).collect();
    Board {
        frames: seen(true),
        inks: d
            .strokes
            .iter()
            .filter(|s| !s.points.is_empty())
            .map(|s| Ink {
                id: s.id.clone(),
                points: flat(s.points.iter().map(|p| (p.x, p.y))),
                widths: s.widths().unwrap_or_else(|| vec![s.stroke_width]).iter().map(|w| *w as f32).collect(),
                color: s.color.clone(),
                marker: s.kind == StrokeKind::Highlighter,
            })
            .collect(),
        lines: geom::edge_paths(d)
            .into_iter()
            .map(|(i, p)| {
                let e = &d.edges[i];
                let (from_arrow, to_arrow) = e.arrows();
                BoardLine { id: e.id.clone(), from: e.from_node_id.clone(), to: e.to_node_id.clone(), points: flat(p.sample(if matches!(e.style, EdgeStyle::Straight) { 2 } else { 24 }).into_iter()), from_arrow, to_arrow, label: e.label.trim().into(), style: e.style.name().into(), color: e.preset().map(|p| p.dark.to_string()).or_else(|| e.color.clone()) }
            })
            .collect(),
        nodes: seen(false),
        around: d.content_bounds().map(|r| vec![r.x as f32, r.y as f32, r.right() as f32, r.bottom() as f32]).unwrap_or_default(),
        whole: false,
    }
}

fn read(s: &Store, page: &str, block: &str) -> Res<(String, CanvasData)> {
    let b = s.load_blocks(page)?.into_iter().find(|b| b.id == block).context("the canvas is gone")?;
    ensure!(b.kind == "canvas", "not a canvas");
    let d = if b.text.trim().is_empty() { CanvasData::default() } else { CanvasData::parse(&b.text).map_err(|e| anyhow::anyhow!("a canvas that cannot be read: {e:?}"))? };
    Ok((b.text, d))
}

/// Something done to a canvas. `ids` are cards, strokes and arrows, whichever they are.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum CanvasAct {
    /// `kind`: `text`, `frame`, or the look of a shape. Around `x`, `y`.
    Add { id: String, kind: String, text: String, x: f32, y: f32, color: Option<String> },
    AddLink { id: String, url: String, x: f32, y: f32 },
    AddPage { id: String, page: String, title: String, x: f32, y: f32 },
    Join { from: String, to: String },
    Move { ids: Vec<String>, dx: f32, dy: f32 },
    /// The other corner stays where it is.
    Size { id: String, width: f32, height: f32 },
    /// Degrees, clockwise.
    Turn { ids: Vec<String>, by: f32 },
    /// Of a card, or the name of an arrow.
    Write { id: String, text: String },
    /// What an arrow is like.
    Line { id: String, style: String, from_arrow: bool, to_arrow: bool },
    Group { ids: Vec<String>, on: bool },
    /// Neither moved, turned nor made larger.
    Lock { ids: Vec<String>, on: bool },
    /// `kind`: one of [`canvas_templates`].
    Template { kind: String, x: f32, y: f32 },
    /// `None`: the colour of the theme.
    Paint { ids: Vec<String>, color: Option<String> },
    Copy { ids: Vec<String> },
    Layer { ids: Vec<String>, front: bool },
    Remove { ids: Vec<String> },
}

const TEMPLATES: [(&str, cv::Template); 4] =
    [("mindmap", cv::Template::MindMap), ("flowchart", cv::Template::Flowchart), ("journey", cv::Template::UserJourney), ("swot", cv::Template::Swot)];

/// The templates of a canvas; `views-canvas-tpl-` and each one is its name.
#[uniffi::export]
pub fn canvas_templates() -> Vec<String> {
    TEMPLATES.iter().map(|t| t.0.to_string()).collect()
}

/// Beside what it copies.
const ASIDE: f64 = 24.;

/// Does it, and says what is chosen afterwards.
fn act(d: &mut CanvasDoc, a: CanvasAct) -> Vec<String> {
    let place = |d: &mut CanvasDoc, mut n: Node, x: f32, y: f32| {
        n.x = short(x as f64 - n.width / 2.);
        n.y = short(y as f64 - n.height / 2.);
        vec![d.add_node(n)]
    };
    let strokes = |d: &CanvasDoc, ids: &[String]| d.data.strokes.iter().filter(|s| ids.contains(&s.id)).map(|s| s.id.clone()).collect::<Vec<_>>();
    match a {
        CanvasAct::Add { id, kind, text, x, y, color } => {
            let (ty, shape, w, h) = match kind.as_str() {
                "text" => (NodeType::Text, ShapeType::Rectangle, 200., 120.),
                "frame" => (NodeType::Frame, ShapeType::Rectangle, 480., 320.),
                "ellipse" => (NodeType::Shape, ShapeType::Ellipse, 160., 110.),
                "diamond" => (NodeType::Shape, ShapeType::Diamond, 150., 130.),
                "triangle" => (NodeType::Shape, ShapeType::Triangle, 150., 130.),
                _ => (NodeType::Shape, ShapeType::Rectangle, 160., 100.),
            };
            let n = Node { shape, width: w, height: h, text, color, ..Node::new(id, ty) };
            place(d, n, x, y)
        }
        CanvasAct::AddLink { id, url, x, y } => {
            let mut n = Node { width: 280., height: 230., text: url.clone(), ..Node::new(id, NodeType::Link) };
            n.set_ex("url", Some(url));
            place(d, n, x, y)
        }
        CanvasAct::AddPage { id, page, title, x, y } => {
            let mut n = Node { width: 320., height: 220., text: title, ..Node::new(id, NodeType::Page) };
            n.set_ex("pageId", Some(page));
            place(d, n, x, y)
        }
        CanvasAct::Join { from, to } => d.add_edge(&from, &to, EdgeStyle::Arrow).into_iter().collect(),
        CanvasAct::Move { ids, dx, dy } => {
            let (nodes, inks) = (d.move_set(&ids), strokes(d, &ids));
            d.move_by(&nodes, dx as f64, dy as f64);
            d.move_strokes(&inks, dx as f64, dy as f64);
            d.refit_frames(&nodes);
            ids
        }
        CanvasAct::Size { id, width, height } => {
            d.edit_nodes(std::slice::from_ref(&id), |n| {
                let (w, h) = (short(width.max(40.) as f64) - n.width, short(height.max(30.) as f64) - n.height);
                let (s, c) = n.rotation.sin_cos();
                let new = cv::resized(n, cv::Handle::SE, (w * c - h * s, w * s + h * c), false);
                (n.x, n.y, n.width, n.height) = (short(new.x), short(new.y), short(new.width), short(new.height));
            });
            vec![id]
        }
        CanvasAct::Turn { ids, by } => {
            d.rotate_by(&ids, (by as f64).to_radians());
            ids
        }
        CanvasAct::Write { id, text } => {
            if d.data.edges.iter().any(|e| e.id == id) {
                d.edit_edges(std::slice::from_ref(&id), |e| e.label = text.trim().to_string());
            } else {
                d.set_text(&id, &text);
            }
            vec![id]
        }
        CanvasAct::Line { id, style, from_arrow, to_arrow } => {
            d.edit_edges(std::slice::from_ref(&id), |e| {
                e.style = match style.as_str() {
                    "straight" => EdgeStyle::Straight,
                    "curve" => EdgeStyle::Curve,
                    "bezier" => EdgeStyle::Bezier,
                    _ => EdgeStyle::Arrow,
                };
                e.set_arrows(from_arrow, to_arrow);
            });
            vec![id]
        }
        CanvasAct::Group { ids, on } => {
            if on { d.group(&ids).is_some() } else { d.ungroup(&ids) };
            ids
        }
        CanvasAct::Lock { ids, on } => {
            d.set_locked(&ids, on);
            ids
        }
        CanvasAct::Template { kind, x, y } => match TEMPLATES.iter().find(|t| t.0 == kind) {
            Some(t) => d.insert(cv::template(t.1), (x as f64, y as f64)),
            None => Vec::new(),
        },
        CanvasAct::Paint { ids, color } => {
            let c = color.map_or(ColorChoice::None, |c| match cv::PRESETS.iter().find(|p| p.dark.eq_ignore_ascii_case(&c)) {
                Some(p) => ColorChoice::Preset(p.id),
                None => ColorChoice::Custom(c),
            });
            d.edit_nodes(&ids, |n| n.set_color_choice(&c));
            d.edit_edges(&ids, |e| e.set_color_choice(&c));
            let hex = c.parts().0.unwrap_or_else(|| "#000000".into());
            d.data.strokes.iter_mut().filter(|s| ids.contains(&s.id)).for_each(|s| s.color = hex.clone());
            ids
        }
        CanvasAct::Copy { ids } => {
            let mut out = d.duplicate(&ids, ASIDE);
            let more: Vec<Stroke> = d.data.strokes.iter().filter(|s| ids.contains(&s.id)).cloned().collect();
            for mut s in more {
                s.id = cv::new_id();
                s.points.iter_mut().for_each(|p| {
                    p.x = short(p.x + ASIDE);
                    p.y = short(p.y + ASIDE);
                });
                out.push(s.id.clone());
                d.data.strokes.push(s);
            }
            out
        }
        CanvasAct::Layer { ids, front } => {
            d.reorder(&ids, front);
            ids
        }
        CanvasAct::Remove { ids } => {
            let inks = strokes(d, &ids);
            d.delete_all(&ids, &ids, &inks);
            Vec::new()
        }
    }
}

const WHOLE: &str = "fullPage";

/// It is the whole page when the page opens (`crates/app/src/full_page.rs`).
pub(crate) fn whole(b: &Block) -> bool {
    b.kind == "canvas" && b.extra.get(WHOLE).and_then(Value::as_bool) == Some(true)
}

/// `points` are x and y, one after another.
fn pairs(points: &[f32]) -> impl Iterator<Item = (f64, f64)> + '_ {
    points.chunks_exact(2).map(|p| (p[0] as f64, p[1] as f64))
}

/// What a hand draws does not need more than hundredths.
fn short(v: f64) -> f64 {
    (v * 100.).round() / 100.
}

#[uniffi::export]
impl Notebook {
    pub fn canvas(&self, page: String, block: String) -> Result<Board> {
        self.read(|s| Ok(Board { whole: s.load_blocks(&page)?.iter().any(|b| b.id == block && whole(b)), ..look(&read(s, &page, &block)?.1) }))
    }

    /// A stroke called `id`. `pressures`: one for each point, from 0 to 1, or none if whatever drew it does not know.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&self, page: String, block: String, id: String, points: Vec<f32>, pressures: Vec<f32>, color: String, width: f32, marker: bool) -> Result<()> {
        self.change(&page, None, |s| {
            let (was, mut d) = read(s, &page, &block)?;
            let points: Vec<Pt> = pairs(&points).filter(|p| p.0.is_finite() && p.1.is_finite()).map(|(x, y)| Pt { x: short(x), y: short(y) }).collect();
            ensure!(!points.is_empty(), "a stroke without points");
            let pressures = (pressures.len() == points.len() && !marker).then(|| pressures.iter().map(|p| short(*p as f64)).collect());
            d.strokes.push(Stroke { id, points, color, stroke_width: short(width as f64), kind: if marker { StrokeKind::Highlighter } else { StrokeKind::Ink }, pressures, extra: Default::default() });
            s.edit_block_text(&page, &block, &was, &d.encode())?;
            Ok(())
        })
    }

    /// Does something to a canvas, and says what is chosen afterwards.
    pub fn canvas_do(&self, page: String, block: String, what: CanvasAct) -> Result<Vec<String>> {
        self.change(&page, None, |s| {
            let (was, d) = read(s, &page, &block)?;
            let mut d = CanvasDoc::new(d);
            let chosen = act(&mut d, what);
            s.edit_block_text(&page, &block, &was, &d.data.encode())?;
            Ok(chosen)
        })
    }

    /// A photograph on the canvas, around `x`, `y`.
    #[allow(clippy::too_many_arguments)]
    pub fn canvas_picture(&self, page: String, block: String, id: String, bytes: Vec<u8>, name: String, x: f32, y: f32, width: f32, height: f32) -> Result<()> {
        self.change(&page, None, |s| {
            let path = crate::more::store_picture(s, &bytes, &name)?;
            if let Some(h) = folio_store::attachments::attachment_hash_from_path(&path) {
                s.add_attachment_ref(&h, &page, &block)?;
            }
            let (was, d) = read(s, &page, &block)?;
            let mut d = CanvasDoc::new(d);
            let (w, h) = (short(width as f64), short(height as f64));
            d.add_node(Node { x: short(x as f64 - w / 2.), y: short(y as f64 - h / 2.), width: w, height: h, image_url: Some(path), ..Node::new(id, NodeType::Image) });
            s.edit_block_text(&page, &block, &was, &d.data.encode())?;
            Ok(())
        })
    }

    /// The file at `path` on the canvas, around `x`, `y`: a card that opens it.
    #[allow(clippy::too_many_arguments)]
    pub fn canvas_file(&self, page: String, block: String, id: String, path: String, x: f32, y: f32) -> Result<()> {
        self.change(&page, None, |s| {
            let (name, at, size) = crate::rich::keep_file(s, std::path::Path::new(&path))?;
            if let Some(h) = attachment_hash_from_path(&at) {
                s.add_attachment_ref(&h, &page, &block)?;
            }
            let (was, d) = read(s, &page, &block)?;
            let mut d = CanvasDoc::new(d);
            let mut n = Node { width: 240., height: 150., x: short(x as f64 - 120.), y: short(y as f64 - 75.), text: name.clone(), ..Node::new(id, NodeType::File) };
            n.set_ex("file", Some(at));
            n.set_ex("fileName", Some(name));
            n.extra.insert("fileSize".into(), size.into());
            d.add_node(n);
            s.edit_block_text(&page, &block, &was, &d.data.encode())?;
            Ok(())
        })
    }

    /// Ask the web of a link card for its title, what it is about and its picture, and keep them. It goes to the network. Says whether it answered.
    pub fn canvas_link(&self, page: String, block: String, id: String) -> Result<bool> {
        let url = self.read(|s| Ok(read(s, &page, &block)?.1.node(&id).and_then(|n| n.url().map(str::to_string))))?;
        let Some(url) = url else { return Ok(false) };
        let Ok(got) = preview::keep(&url, |b| ending(b).is_some()) else { return Ok(false) };
        self.write(|s| {
            let (was, mut d) = read(s, &page, &block)?;
            if d.node(&id).and_then(|n| n.url()) != Some(url.as_str()) {
                return Ok(false);
            }
            let picture = match got.image.and_then(|b| ending(&b).map(|e| (b, e))) {
                Some((b, e)) => Some(crate::more::store_picture(s, &b, &format!("web.{e}"))?),
                None => None,
            };
            if let Some(h) = picture.as_deref().and_then(attachment_hash_from_path) {
                s.add_attachment_ref(&h, &page, &block)?;
            }
            let Some(n) = d.node_mut(&id) else { return Ok(false) };
            n.set_ex("linkTitle", got.preview.title.clone());
            n.set_ex("linkDescription", got.preview.detail);
            n.set_ex("linkImage", picture);
            if let Some(t) = got.preview.title {
                n.text = t;
            }
            s.edit_block_text(&page, &block, &was, &d.encode())?;
            Ok(true)
        })
    }

    /// What is chosen, to be put somewhere else. `None`: nothing of it is there.
    pub fn canvas_take(&self, page: String, block: String, ids: Vec<String>) -> Result<Option<Taken>> {
        self.read(|s| {
            let d = CanvasDoc::new(read(s, &page, &block)?.1);
            let inks: Vec<String> = d.data.strokes.iter().filter(|k| ids.contains(&k.id)).map(|k| k.id.clone()).collect();
            Ok(d.copy(&ids, &inks).map(|c| Taken { text: cv::clip::plain_text(&c), clip: cv::clip::encode(&c) }))
        })
    }

    /// What was taken from this canvas or another, around `x`, `y`. Says what is chosen afterwards.
    pub fn canvas_put(&self, page: String, block: String, clip: String, x: f32, y: f32) -> Result<Vec<String>> {
        self.change(&page, None, |s| {
            let c = cv::clip::decode(&clip).context("not something of a canvas")?;
            let Some(b) = cv::clip::bounds(&c) else { return Ok(Vec::new()) };
            let (was, d) = read(s, &page, &block)?;
            let mut d = CanvasDoc::new(d);
            let (cx, cy) = b.center();
            let (mut ids, inks) = d.paste(&c, (short(x as f64 - cx), short(y as f64 - cy)));
            ids.extend(inks);
            // Its files are this block's too now. Those of another notebook are not here.
            for at in c.nodes.iter().flat_map(|n| [n.image_url.as_deref(), n.ex("file"), n.ex("linkImage")]).flatten() {
                if let Some(h) = attachment_hash_from_path(at)
                    && s.attachment_info(&h)?.is_some()
                {
                    s.add_attachment_ref(&h, &page, &block)?;
                }
            }
            s.edit_block_text(&page, &block, &was, &d.data.encode())?;
            Ok(ids)
        })
    }

    /// The canvas as a picture in `room`: a PNG, or an SVG. `None`: it is empty.
    pub fn canvas_out(&self, page: String, block: String, svg: bool, room: String) -> Result<Option<String>> {
        let drawn = self.read(|s| {
            let (text, d) = read(s, &page, &block)?;
            if d.nodes.is_empty() && d.strokes.is_empty() {
                return Ok(None);
            }
            let mut find = |u: &str| attachment_hash_from_path(u).and_then(|h| s.read_attachment(&h).ok());
            Ok(folio_interop::canvas::svg(&text, &Default::default(), &mut find))
        })?;
        let Some(drawn) = drawn else { return Ok(None) };
        let at = std::path::Path::new(&room).join(if svg { "lienzo.svg" } else { "lienzo.png" });
        let bytes = if svg { drawn.into_bytes() } else { folio_interop::canvas::png(&drawn, 4096).map_err(|e| crate::Problem::Other { text: format!("{e:#}") })? };
        std::fs::write(&at, bytes).map_err(|e| crate::Problem::Other { text: e.to_string() })?;
        Ok(Some(at.to_string_lossy().into_owned()))
    }

    /// Whether the canvas is the whole page when the page opens.
    pub fn canvas_whole(&self, page: String, block: String, on: bool) -> Result<()> {
        self.change(&page, None, |s| {
            let mut b = s.load_blocks(&page)?.into_iter().find(|b| b.id == block).context("the canvas is gone")?;
            if on { b.extra.insert(WHOLE.into(), true.into()) } else { b.extra.remove(WHOLE) };
            s.update_block_fields(&page, &block, &BlockPatch { extra: Some(b.extra), ..Default::default() })?;
            Ok(())
        })
    }

    /// The strokes called so go.
    pub fn rub_out(&self, page: String, block: String, ids: Vec<String>) -> Result<()> {
        self.change(&page, None, |s| {
            let (was, mut d) = read(s, &page, &block)?;
            d.strokes.retain(|k| !ids.contains(&k.id));
            s.edit_block_text(&page, &block, &was, &d.encode())?;
            Ok(())
        })
    }
}
