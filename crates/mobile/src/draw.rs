//! A canvas on the phone: seen whole, and drawn on with a finger or a pen.

use anyhow::{Context as _, Result as Res, ensure};
use folio_core::canvas::{self as cv, CanvasData, EdgeStyle, NodeType, Pt, ShapeType, Stroke, StrokeKind, geom};
use folio_store::Store;

use crate::Result;
use crate::notebook::Notebook;

/// A canvas as it is drawn, in its own units.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Board {
    pub frames: Vec<BoardNode>,
    pub inks: Vec<Ink>,
    pub lines: Vec<BoardLine>,
    pub nodes: Vec<BoardNode>,
    /// Left, top, right and bottom of what it has; empty: nothing.
    pub around: Vec<f32>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BoardNode {
    /// `rectangle`, `ellipse`, `diamond` or `triangle`.
    pub look: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// Degrees, clockwise.
    pub turned: f32,
    pub text: String,
    /// `#RRGGBB`, on dark and on light.
    pub dark: Option<String>,
    pub light: Option<String>,
    /// The attachment it shows.
    pub picture: Option<String>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BoardLine {
    /// x and y, one after another.
    pub points: Vec<f32>,
    pub from_arrow: bool,
    pub to_arrow: bool,
    pub label: String,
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
        text: n.card_text(),
        dark: n.preset().map(|p| p.dark.to_string()).or_else(|| n.color.clone()),
        light: n.preset().map(|p| p.light.to_string()).or_else(|| n.color.clone()),
        picture: (n.ty == NodeType::Image).then(|| n.image_url.as_deref().and_then(folio_store::attachments::attachment_hash_from_path)).flatten(),
    }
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
                BoardLine { points: flat(p.sample(if matches!(e.style, EdgeStyle::Straight) { 2 } else { 24 }).into_iter()), from_arrow, to_arrow, label: e.label.trim().into(), color: e.preset().map(|p| p.dark.to_string()).or_else(|| e.color.clone()) }
            })
            .collect(),
        nodes: seen(false),
        around: d.content_bounds().map(|r| vec![r.x as f32, r.y as f32, r.right() as f32, r.bottom() as f32]).unwrap_or_default(),
    }
}

fn read(s: &Store, page: &str, block: &str) -> Res<(String, CanvasData)> {
    let b = s.load_blocks(page)?.into_iter().find(|b| b.id == block).context("the canvas is gone")?;
    ensure!(b.kind == "canvas", "not a canvas");
    let d = if b.text.trim().is_empty() { CanvasData::default() } else { CanvasData::parse(&b.text).map_err(|e| anyhow::anyhow!("a canvas that cannot be read: {e:?}"))? };
    Ok((b.text, d))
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
        self.read(|s| Ok(look(&read(s, &page, &block)?.1)))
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
