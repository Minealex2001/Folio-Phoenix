//! The pages and what joins them, already in their places: the layout is the one of the desktop.

use folio_store::Store;
use folio_store::graph_layout::{Edge, Input, Params, Rng, Sim, scatter, section_anchors};
use folio_store::graph_model::{GraphModel, neighbourhood};

use crate::Result;
use crate::more::icon;
use crate::notebook::Notebook;
use crate::page::plain;

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct GraphSpot {
    pub page: String,
    pub title: String,
    pub icon: Option<String>,
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    /// Of its section, from 0; 6 is the colour of the others.
    pub color: u8,
    /// How far from the page of the middle.
    pub hop: u8,
    /// Its name is always seen.
    pub main: bool,
    pub links: u32,
    /// Its place in [`GraphLook::sections`].
    pub section: u32,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct GraphSection {
    pub name: String,
    /// As [`GraphSpot::color`].
    pub color: u8,
    pub count: u32,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct GraphTie {
    pub a: u32,
    pub b: u32,
    /// One is inside the other.
    pub folder: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct GraphLook {
    pub spots: Vec<GraphSpot>,
    pub ties: Vec<GraphTie>,
    /// How many there are, seen or not.
    pub total: u32,
    pub sections: Vec<GraphSection>,
}

fn sections(m: &GraphModel) -> Vec<GraphSection> {
    m.sections.iter().map(|s| GraphSection { name: plain(&s.name), color: s.colour as u8, count: s.count as u32 }).collect()
}

/// At most around a page, as on the desktop.
const AROUND: usize = 40;
const SLICE: i64 = 5_000;

/// What says who names whom is made here, and what came from another device may not be in it yet.
pub(crate) fn index(s: &mut Store) -> anyhow::Result<()> {
    let now = s.link_index_status()?;
    if now.built && now.dirty == 0 {
        return Ok(());
    }
    let mut at = 0;
    while let Some(next) = s.links_build_step(at, SLICE)? {
        at = next;
    }
    Ok(())
}

fn whole(m: &GraphModel, folders: bool, alone: bool) -> GraphLook {
    let kept: Vec<usize> = (0..m.nodes.len()).filter(|&i| alone || !m.nodes[i].orphan()).collect();
    let mut at = vec![None; m.nodes.len()];
    for (k, &i) in kept.iter().enumerate() {
        at[i] = Some(k as u32);
    }
    let ties: Vec<GraphTie> = m.edges.iter().filter(|e| folders || !e.hier).filter_map(|e| Some(GraphTie { a: at[e.from as usize]?, b: at[e.to as usize]?, folder: e.hier })).collect();
    let n = kept.len();
    let scale = (n as f32 / 119.).sqrt().max(1.);
    let anchors = section_anchors(m.sections.len(), 185. * scale);
    let of = |k: usize| anchors[m.nodes[kept[k]].section];
    let radius: Vec<f32> = kept
        .iter()
        .map(|&i| {
            let x = &m.nodes[i];
            let r = 4. + (x.degree() as f32).sqrt() * 2.7;
            if x.depth == 0 && x.children > 0 { r.max(8.) } else { r }
        })
        .collect();
    let init = scatter(n, 7, 90. * scale, |k| of(k).map(|v| v * 0.55));
    let spots = settle(radius, &ties, init, (0..n).map(|k| Some(of(k))).collect(), vec![false; n], folders, Params::full(n));
    GraphLook { spots: spots.into_iter().zip(&kept).map(|((r, p), &i)| spot(m, i, r, p, 0, m.nodes[i].depth == 0)).collect(), ties, total: m.nodes.len() as u32, sections: sections(m) }
}

fn around(m: &GraphModel, centre: usize, depth: u8, folders: bool, aspect: f32) -> GraphLook {
    let near = neighbourhood(m, centre, depth.clamp(1, 3), folders, AROUND);
    let n = near.nodes.len();
    let ties: Vec<GraphTie> = near.edges.iter().map(|&(a, b, folder)| GraphTie { a, b, folder }).collect();
    let mut rng = Rng(3 + depth as u64);
    let init = (0..n).map(|k| if k == 0 { [0., 0.] } else { [(rng.unit() - 0.5) * 40. + 1., (rng.unit() - 0.5) * 40.] }).collect();
    let radius = near.nodes.iter().enumerate().map(|(k, &i)| if k == 0 { 11. } else { 4.5 + (m.nodes[i as usize].degree() as f32).sqrt() * 1.9 }).collect();
    let mut fixed = vec![false; n];
    fixed[0] = true;
    let spots = settle(radius, &ties, init, vec![None; n], fixed, folders, Params::local(aspect));
    let spots = spots.into_iter().enumerate().map(|(k, (r, p))| spot(m, near.nodes[k] as usize, r, p, near.hop[k], k == 0)).collect();
    GraphLook { spots, ties, total: near.total as u32, sections: sections(m) }
}

fn settle(radius: Vec<f32>, ties: &[GraphTie], init: Vec<[f32; 2]>, anchor: Vec<Option<[f32; 2]>>, fixed: Vec<bool>, hier_on: bool, p: Params) -> Vec<(f32, [f32; 2])> {
    if radius.is_empty() {
        return Vec::new();
    }
    let on = vec![true; radius.len()];
    let input = Input { radius, edges: ties.iter().map(|t| Edge { a: t.a, b: t.b, hier: t.folder }).collect(), init, anchor, fixed, on, hier_on };
    let mut sim = Sim::new(&input, p);
    sim.settle(600);
    input.radius.iter().copied().zip(sim.positions().iter().copied()).collect()
}

fn spot(m: &GraphModel, i: usize, radius: f32, p: [f32; 2], hop: u8, main: bool) -> GraphSpot {
    let x = &m.nodes[i];
    GraphSpot { page: x.id.clone(), title: plain(x.display_title()), icon: icon(x.emoji.clone()), x: p[0], y: p[1], radius, color: m.sections[x.section].colour as u8, hop, main, links: x.degree(), section: x.section as u32 }
}

#[uniffi::export]
impl Notebook {
    /// Around `page`, up to `depth` steps from it; `None`: the whole notebook, with the pages that nothing joins if `alone`.
    pub fn graph(&self, page: Option<String>, depth: u8, folders: bool, alone: bool, aspect: f32) -> Result<GraphLook> {
        let g = self.here(|s| {
            index(s)?;
            s.graph(true)
        })?;
        // The notebook is free again while they find their place.
        let m = GraphModel::build(g);
        Ok(match page {
            None => whole(&m, folders, alone),
            Some(p) => match m.index_of(&p) {
                Some(i) => around(&m, i as usize, depth, folders, aspect),
                None => GraphLook { spots: Vec::new(), ties: Vec::new(), total: 0, sections: Vec::new() },
            },
        })
    }
}
