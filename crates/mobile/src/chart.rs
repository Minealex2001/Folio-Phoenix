//! The chart view of a database: the scene of `folio_core::database::chart`, for Compose to paint.

use std::sync::Arc;

use anyhow::Context as _;
use folio_core::database::chart::{self, At, Chart, Figures, Ink, Paint, Scene, Shape, Side};
use folio_core::database::{ViewType, query};

use crate::Result;
use crate::data::{ctx, read};
use crate::notebook::Notebook;
use crate::page;
use crate::rich::block_of;

/// A line across the chart.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChartMark {
    pub value: f64,
    pub label: String,
}

/// What a chart is set up with. Without choices it is a switch, and `now` is «1» when it is on.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChartOption {
    pub what: String,
    pub name: String,
    pub now: String,
    pub choices: Vec<ChartChoice>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChartChoice {
    pub id: String,
    pub name: String,
    /// Of a colour: what it looks like.
    pub rgb: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum ChartInk {
    Strong,
    Soft,
    Grid,
    Is { rgb: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct ChartSpot {
    pub x: f32,
    pub y: f32,
}

/// In dp. `group` is what it is of, for the others to step back when it is touched.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum ChartShape {
    Slice { outline: Vec<ChartSpot>, rgb: u32, group: u32 },
    /// Its corners from the top left, clockwise.
    Block { x: f32, y: f32, w: f32, h: f32, round: Vec<f32>, rgb: u32, group: Option<u32> },
    Line { points: Vec<ChartSpot>, width: f32, ink: ChartInk, dashed: bool },
    Area { points: Vec<ChartSpot>, base: f32, rgb: u32 },
    Dot { x: f32, y: f32, r: f32, rgb: u32, group: u32 },
    /// `y`: the middle of its line. `side`: 0 it starts at `x`, 1 it is centred there, 2 it ends there.
    Words { x: f32, y: f32, text: String, size: f32, serif: bool, ink: ChartInk, side: u8, group: Option<u32> },
}

/// What is under a finger.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChartHit {
    pub group: u32,
    /// Its name and its value.
    pub says: String,
    pub name: String,
    pub rows: Vec<String>,
}

/// A chart, laid out for a width.
#[derive(uniffi::Object)]
pub struct ChartDrawing {
    scene: Scene,
    figures: Figures,
    chart: Chart,
    ids: Vec<String>,
}

fn rgb(c: chart::Rgb) -> u32 {
    u32::from_be_bytes([0xff, c[0], c[1], c[2]])
}

fn ink(i: Ink) -> ChartInk {
    match i {
        Ink::Strong => ChartInk::Strong,
        Ink::Soft => ChartInk::Soft,
        Ink::Grid => ChartInk::Grid,
        Ink::Is(c) => ChartInk::Is { rgb: rgb(c) },
    }
}

fn paint(accent: u32, dark: bool) -> Paint {
    let [_, r, g, b] = accent.to_be_bytes();
    Paint { accent: [r, g, b], dark }
}

#[uniffi::export]
impl ChartDrawing {
    pub fn height(&self) -> f32 {
        self.scene.height
    }

    /// There is something to draw.
    pub fn some(&self) -> bool {
        !self.figures.is_empty() || self.chart.kind == chart::ChartKind::Number
    }

    /// For who does not see it.
    pub fn says(&self) -> String {
        let each: Vec<String> = (0..self.figures.groups.len()).map(|group| self.figures.tip(&self.chart, At { group, serie: None })).collect();
        format!("{}: {}. {}", self.figures.says, self.figures.say(self.figures.total), each.join("; "))
    }

    /// `grown`: how much of it has come up yet, from 0 to 1.
    pub fn shapes(&self, grown: f32) -> Vec<ChartShape> {
        let spots = |p: &[(f32, f32)]| p.iter().map(|p| ChartSpot { x: p.0, y: p.1 }).collect();
        self.scene
            .grown(grown)
            .shapes
            .iter()
            .map(|s| match s.clone() {
                Shape::Slice { x, y, outer, inner, from, to, rgb: c, at } => {
                    let outline = Scene::outline(outer, inner, from, to, 2.).into_iter().map(|p| ChartSpot { x: x + p.0, y: y + p.1 }).collect();
                    ChartShape::Slice { outline, rgb: rgb(c), group: at.group as u32 }
                }
                Shape::Block { x, y, w, h, round, rgb: c, at, .. } => ChartShape::Block { x, y, w, h, round: round.to_vec(), rgb: rgb(c), group: at.map(|a| a.group as u32) },
                Shape::Line { points, width, ink: i, dashed, .. } => ChartShape::Line { points: spots(&points), width, ink: ink(i), dashed },
                Shape::Area { points, base, rgb: c } => ChartShape::Area { points: spots(&points), base, rgb: rgb(c) },
                Shape::Dot { x, y, r, rgb: c, at, .. } => ChartShape::Dot { x, y, r, rgb: rgb(c), group: at.group as u32 },
                Shape::Text { x, y, text, size, serif, ink: i, side, at } => ChartShape::Words {
                    x,
                    y,
                    text,
                    size,
                    serif,
                    ink: ink(i),
                    side: match side {
                        Side::Left => 0,
                        Side::Middle => 1,
                        Side::Right => 2,
                    },
                    group: at.map(|a| a.group as u32),
                },
            })
            .collect()
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<ChartHit> {
        let at = self.scene.hit(x, y)?;
        let g = self.figures.groups.get(at.group)?;
        Some(ChartHit { group: at.group as u32, says: self.figures.tip(&self.chart, at), name: g.name.clone(), rows: g.rows.iter().filter_map(|&i| self.ids.get(i).cloned()).collect() })
    }
}

#[uniffi::export]
impl Notebook {
    /// The chart of a view, `width` dp wide. `accent`: the colour of the app (ARGB).
    pub fn data_chart(&self, page: String, block: String, view: Option<String>, find: String, width: f32, accent: u32, dark: bool) -> Result<Arc<ChartDrawing>> {
        self.read(|s| {
            let db = read(s, &block_of(s, &page, &block)?)?;
            let v = view.as_deref().and_then(|v| db.view(v)).unwrap_or_else(|| db.active_view());
            anyhow::ensure!(v.ty == ViewType::Chart, "not a chart");
            let figures = chart::read(&db, v, &query::view_rows(&db, v, ctx(), &find), ctx());
            let scene = chart::scene(&figures, &v.chart, width, paint(accent, dark));
            Ok(Arc::new(ChartDrawing { scene, figures, chart: v.chart.clone(), ids: db.rows.iter().map(|r| r.id.clone()).collect() }))
        })
    }

    pub fn data_chart_options(&self, page: String, block: String, view: String, accent: u32, dark: bool) -> Result<ChartSetup> {
        self.read(|s| {
            let db = read(s, &block_of(s, &page, &block)?)?;
            let c = &db.view(&view).context("the view is gone")?.chart;
            let color = |what: chart::What, id: &str| chart::Theme::from_stored(id).filter(|_| what == chart::What::Theme).map(|t| rgb(chart::base(t, paint(accent, dark))));
            Ok(ChartSetup {
                options: c
                    .options(&db)
                    .into_iter()
                    .map(|o| ChartOption {
                        what: o.what.stored().into(),
                        choices: o.choices.iter().map(|x| ChartChoice { id: x.id.clone(), name: page::plain(&x.label), rgb: color(o.what, &x.id) }).collect(),
                        name: o.label,
                        now: o.now,
                    })
                    .collect(),
                caption: c.caption.clone(),
                marks: c.marks.iter().map(|m| ChartMark { value: m.value, label: m.label.clone() }).collect(),
                axes: c.kind.axes(),
            })
        })
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChartSetup {
    pub options: Vec<ChartOption>,
    pub caption: String,
    pub marks: Vec<ChartMark>,
    /// It has axes, so lines can go across it.
    pub axes: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_core::database::Database;

    #[test]
    fn a_chart_is_drawn_and_touched() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = folio_store::Store::create(dir.path().join("a.folio"), Default::default()).unwrap();
        let page = s.create_page(None, "Cuentas").unwrap().id;
        page::add(&mut s, &page, None, "chart", "", None, "c").unwrap();
        let b = block_of(&s, &page, "c").unwrap();
        assert_eq!(b.kind, "database");
        let mut db: Database = Database::parse(&b.text).unwrap();
        let tags = db.properties[1].options.clone();
        for (t, n) in [(0, 30), (1, 10)] {
            db.add_row_with(&[("p_name", format!("fila {t}").into()), ("p_tag", tags[t].clone().into()), ("p_amount", n.into())]);
        }
        let v = db.active_view();
        let figures = chart::read(&db, v, &query::view_rows(&db, v, ctx(), ""), ctx());
        let d = ChartDrawing { scene: chart::scene(&figures, &v.chart, 360., paint(0xff5e7a2e, false)), figures, chart: v.chart.clone(), ids: db.rows.iter().map(|r| r.id.clone()).collect() };
        assert!(d.some() && d.height() > 100.);
        let shapes = d.shapes(1.);
        let slices: Vec<&Vec<ChartSpot>> = shapes.iter().filter_map(|s| if let ChartShape::Slice { outline, .. } = s { Some(outline) } else { None }).collect();
        assert_eq!(slices.len(), 2);
        assert!(shapes.iter().all(|s| !matches!(s, ChartShape::Slice { rgb, .. } if rgb >> 24 != 0xff)));
        // The middle of what is drawn of the first one is touched, and says it.
        let (p, q) = (slices[0][slices[0].len() / 4], slices[0][slices[0].len() * 3 / 4]);
        let hit = d.hit((p.x + q.x) / 2., (p.y + q.y) / 2.).unwrap();
        assert_eq!((hit.name.as_str(), hit.rows.len()), (tags[0].as_str(), 1));
        assert!(hit.says.contains("30") && d.says().contains(&tags[1]));
        assert!(d.hit(1., 1.).is_none());
    }
}
