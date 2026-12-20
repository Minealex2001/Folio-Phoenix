//! The data behind the graph screens: pages as nodes, links and folder membership as edges,
//! sections (top-level folders) for the colours, neighbourhoods for the local graph. Pure.

use folio_i18n::tr;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;

use folio_store::Graph;

use crate::opener::open_reader;

/// Colours of the legend (indices into the palette the view builds from the theme); the last one is
/// "everything else".
pub const SECTION_COLOURS: usize = 6;
/// Index of the neutral colour.
pub const OTHER_COLOUR: usize = SECTION_COLOURS;

#[derive(Clone, Debug)]
pub struct GNode {
    pub id: String,
    pub title: String,
    pub emoji: Option<String>,
    pub parent: Option<u32>,
    /// Index into [`GraphModel::sections`].
    pub section: usize,
    /// Pages whose parent this is.
    pub children: u32,
    pub in_links: u32,
    pub out_links: u32,
    /// Nesting level (0 for a top-level page).
    pub depth: u16,
}

impl GNode {
    /// Links in and out (what sizes the node).
    pub fn degree(&self) -> u32 {
        self.in_links + self.out_links
    }
    /// No link with any other page.
    pub fn orphan(&self) -> bool {
        self.degree() == 0
    }
    pub fn display_title(&self) -> &str {
        if self.title.trim().is_empty() { folio_i18n::tr_static!("common-untitled") } else { self.title.trim() }
    }
}

/// A link (`from` links to `to`) or a folder edge (`from` is the parent).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GEdge {
    pub from: u32,
    pub to: u32,
    pub hier: bool,
}

#[derive(Clone, Debug)]
pub struct Section {
    pub name: String,
    pub count: usize,
    /// Palette slot (see [`SECTION_COLOURS`]).
    pub colour: usize,
}

#[derive(Clone, Debug, Default)]
pub struct GraphModel {
    pub nodes: Vec<GNode>,
    /// Link edges first, then folder edges.
    pub edges: Vec<GEdge>,
    pub link_edges: usize,
    pub sections: Vec<Section>,
    link_adj: Vec<Vec<u32>>,
    hier_adj: Vec<Vec<u32>>,
    index: HashMap<String, u32>,
}

impl GraphModel {
    pub fn build(g: Graph) -> Self {
        let index: HashMap<String, u32> = g.nodes.iter().enumerate().map(|(i, n)| (n.id.clone(), i as u32)).collect();
        let n = g.nodes.len();
        // Parent chain: a page whose parent is gone (trashed) counts as top-level.
        let parent: Vec<Option<u32>> = g.nodes.iter().map(|x| x.parent_id.as_ref().and_then(|p| index.get(p).copied())).collect();
        let mut children = vec![0u32; n];
        for p in parent.iter().flatten() {
            children[*p as usize] += 1;
        }
        let mut depth = vec![0u16; n];
        let mut root = vec![0u32; n];
        for i in 0..n {
            let (mut cur, mut d) = (i as u32, 0u16);
            while let Some(p) = parent[cur as usize] {
                cur = p;
                d += 1;
                if d > 64 {
                    break; // a parent loop in a damaged notebook
                }
            }
            depth[i] = d;
            root[i] = cur;
        }
        // Sections: top-level pages that have something below them, biggest first.
        let mut size: HashMap<u32, usize> = HashMap::new();
        for &r in &root {
            *size.entry(r).or_default() += 1;
        }
        let mut roots: Vec<u32> = (0..n as u32).filter(|&i| parent[i as usize].is_none() && children[i as usize] > 0).collect();
        roots.sort_by(|&a, &b| {
            size[&b].cmp(&size[&a]).then_with(|| g.nodes[a as usize].title.cmp(&g.nodes[b as usize].title)).then(a.cmp(&b))
        });
        let mut sections: Vec<Section> = Vec::new();
        let mut section_of_root: HashMap<u32, usize> = HashMap::new();
        for (k, &r) in roots.iter().take(SECTION_COLOURS).enumerate() {
            section_of_root.insert(r, k);
            let t = g.nodes[r as usize].title.trim();
            sections.push(Section { name: if t.is_empty() { folio_i18n::tr_static!("common-untitled").into() } else { t.to_string() }, count: 0, colour: k });
        }
        let mut other: Option<usize> = None;
        let mut nodes: Vec<GNode> = Vec::with_capacity(n);
        for (i, x) in g.nodes.iter().enumerate() {
            let section = match section_of_root.get(&root[i]) {
                Some(&s) => s,
                None => *other.get_or_insert_with(|| {
                    sections.push(Section { name: folio_i18n::tr!("views-graph-other-section").into(), count: 0, colour: OTHER_COLOUR });
                    sections.len() - 1
                }),
            };
            sections[section].count += 1;
            nodes.push(GNode {
                id: x.id.clone(),
                title: x.title.clone(),
                emoji: x.emoji.clone(),
                parent: parent[i],
                section,
                children: children[i],
                in_links: x.in_links,
                out_links: x.out_links,
                depth: depth[i],
            });
        }
        let mut edges: Vec<GEdge> = Vec::with_capacity(g.edges.len() + n);
        let mut link_adj = vec![Vec::new(); n];
        let mut hier_adj = vec![Vec::new(); n];
        let mut seen: HashSet<(u32, u32)> = HashSet::new();
        for e in &g.edges {
            let (Some(&a), Some(&b)) = (index.get(&e.from), index.get(&e.to)) else { continue };
            edges.push(GEdge { from: a, to: b, hier: false });
            // One entry per neighbour even when both pages link to each other.
            if seen.insert((a.min(b), a.max(b))) {
                link_adj[a as usize].push(b);
                link_adj[b as usize].push(a);
            }
        }
        let link_edges = edges.len();
        for (i, p) in parent.iter().enumerate() {
            if let Some(p) = p {
                edges.push(GEdge { from: *p, to: i as u32, hier: true });
                hier_adj[*p as usize].push(i as u32);
                hier_adj[i].push(*p);
            }
        }
        Self { nodes, edges, link_edges, sections, link_adj, hier_adj, index }
    }

    pub fn index_of(&self, id: &str) -> Option<u32> {
        self.index.get(id).copied()
    }

    /// Distinct pages linked with `i` (either direction).
    pub fn link_neighbours(&self, i: usize) -> &[u32] {
        &self.link_adj[i]
    }
    /// Parent and children of `i`.
    pub fn hier_neighbours(&self, i: usize) -> &[u32] {
        &self.hier_adj[i]
    }

    /// The names a page sits under, for the card ("Proyectos › Plan de migración"): the section and,
    /// when it is not top-level, the direct parent.
    pub fn trail(&self, i: usize) -> String {
        let n = &self.nodes[i];
        let sec = &self.sections[n.section].name;
        match n.parent {
            Some(p) if self.nodes[p as usize].depth > 0 => format!("{sec} › {}", self.nodes[p as usize].display_title()),
            _ => sec.clone(),
        }
    }

    /// How many of the pages are not linked with any other.
    pub fn orphans(&self) -> usize {
        self.nodes.iter().filter(|n| n.orphan()).count()
    }
}

/// The neighbourhood of one page.
#[derive(Clone, Debug)]
pub struct Local {
    /// Model indices, the centre first.
    pub nodes: Vec<u32>,
    /// Distance from the centre in hops, per entry of `nodes`.
    pub hop: Vec<u8>,
    /// Edges between the shown nodes, as indices into `nodes`.
    pub edges: Vec<(u32, u32, bool)>,
    /// Pages reachable within the depth before the cap.
    pub total: usize,
}

/// The pages within `depth` hops of `centre` (through links, and through folders when `hier`), at most
/// `max` of them: the nearest first, bigger hubs first among equals.
pub fn neighbourhood(m: &GraphModel, centre: usize, depth: u8, hier: bool, max: usize) -> Local {
    let mut hop: HashMap<u32, u8> = HashMap::from([(centre as u32, 0)]);
    let mut queue = VecDeque::from([centre as u32]);
    while let Some(i) = queue.pop_front() {
        let h = hop[&i];
        if h >= depth {
            continue;
        }
        let hs: &[u32] = if hier { &m.hier_adj[i as usize] } else { &[] };
        for &j in m.link_adj[i as usize].iter().chain(hs) {
            if !hop.contains_key(&j) {
                hop.insert(j, h + 1);
                queue.push_back(j);
            }
        }
    }
    let total = hop.len();
    let mut ids: Vec<u32> = hop.keys().copied().filter(|&i| i as usize != centre).collect();
    ids.sort_by(|&a, &b| {
        hop[&a].cmp(&hop[&b]).then_with(|| m.nodes[b as usize].degree().cmp(&m.nodes[a as usize].degree())).then(a.cmp(&b))
    });
    ids.truncate(max.saturating_sub(1));
    let mut nodes = vec![centre as u32];
    nodes.extend(ids);
    let at: HashMap<u32, u32> = nodes.iter().enumerate().map(|(k, &i)| (i, k as u32)).collect();
    let mut edges = Vec::new();
    for e in &m.edges {
        if e.hier && !hier {
            continue;
        }
        if let (Some(&a), Some(&b)) = (at.get(&e.from), at.get(&e.to)) {
            edges.push((a, b, e.hier));
        }
    }
    let hops = nodes.iter().map(|i| hop[i]).collect();
    Local { nodes, hop: hops, edges, total }
}

/// Lower case with the accents of Spanish (and common Latin) letters removed, for searching.
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(|c| c.to_lowercase())
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

/// Read the whole link graph (every live page, orphans included). Runs on a background thread.
pub fn load(db: &PathBuf) -> Result<GraphModel, String> {
    let work = || -> anyhow::Result<GraphModel> { Ok(GraphModel::build(open_reader(db)?.graph(true)?)) };
    work().map_err(|e| format!("{e:#}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_store::{GraphEdge, GraphNode};

    fn node(id: &str, parent: Option<&str>, o: u32, i: u32) -> GraphNode {
        GraphNode { id: id.into(), title: id.to_uppercase(), emoji: None, parent_id: parent.map(String::from), out_links: o, in_links: i }
    }
    fn edge(a: &str, b: &str) -> GraphEdge {
        GraphEdge { from: a.into(), to: b.into(), weight: 1 }
    }

    /// Two folders (P with a, b; W with c) and a loose page z; a<->b, a->c, c->z.
    fn sample() -> GraphModel {
        GraphModel::build(Graph {
            nodes: vec![
                node("p", None, 0, 0),
                node("a", Some("p"), 2, 1),
                node("b", Some("p"), 1, 1),
                node("w", None, 0, 0),
                node("c", Some("w"), 1, 1),
                node("z", None, 0, 1),
                node("lonely", Some("w"), 0, 0),
            ],
            edges: vec![edge("a", "b"), edge("b", "a"), edge("a", "c"), edge("c", "z")],
        })
    }

    #[test]
    fn sections_follow_the_top_level_folders() {
        let m = sample();
        assert_eq!(m.sections.len(), 3, "P, W and the rest");
        // P (3 pages) and W (3 pages): the tie breaks by title.
        assert_eq!(m.sections[0].name, "P");
        assert_eq!(m.sections[1].name, "W");
        assert_eq!(m.sections[2].name, folio_i18n::tr!("views-graph-other-section"));
        assert_eq!(m.sections[2].colour, OTHER_COLOUR);
        assert_eq!(m.nodes[1].section, 0);
        assert_eq!(m.nodes[4].section, 1);
        assert_eq!(m.nodes[5].section, 2);
        assert_eq!(m.sections.iter().map(|s| s.count).sum::<usize>(), 7);
        assert_eq!(m.nodes[1].depth, 1);
        assert_eq!(m.trail(1), "P");
    }

    #[test]
    fn edges_and_adjacency() {
        let m = sample();
        assert_eq!(m.link_edges, 4);
        assert_eq!(m.edges.len(), 4 + 4, "four links and four folder edges");
        // a<->b is one neighbour each, not two.
        assert_eq!(m.link_neighbours(1).len(), 2, "a: b and c");
        assert_eq!(m.hier_neighbours(0).len(), 2, "p: a and b");
        assert!(m.nodes[6].orphan());
        assert_eq!(m.orphans(), 3, "p, w and lonely");
    }

    #[test]
    fn neighbourhood_by_depth_and_hierarchy() {
        let m = sample();
        let a = m.index_of("a").unwrap() as usize;
        let one = neighbourhood(&m, a, 1, false, 40);
        assert_eq!(one.nodes.len(), 3, "a, b, c");
        assert_eq!(one.nodes[0] as usize, a);
        assert_eq!(one.total, 3);
        let two = neighbourhood(&m, a, 2, false, 40);
        assert_eq!(two.nodes.len(), 4, "z joins at two hops");
        assert!(two.hop.contains(&2));
        // Hierarchy brings the folder (and through it the sibling's folder edges).
        let h = neighbourhood(&m, a, 1, true, 40);
        assert_eq!(h.nodes.len(), 4, "p joins");
        assert!(h.edges.iter().any(|e| e.2));
        assert!(neighbourhood(&m, a, 1, false, 40).edges.iter().all(|e| !e.2));
    }

    #[test]
    fn neighbourhood_cap_keeps_the_nearest_and_reports_the_total() {
        let m = sample();
        let a = m.index_of("a").unwrap() as usize;
        let l = neighbourhood(&m, a, 3, true, 3);
        assert_eq!(l.nodes.len(), 3);
        assert!(l.total > 3);
        assert!(l.hop.iter().all(|&h| h <= 1), "the cap drops the far ones first");
        for &(x, y, _) in &l.edges {
            assert!((x as usize) < 3 && (y as usize) < 3);
        }
    }

    #[test]
    fn a_missing_parent_makes_a_page_top_level_and_loops_do_not_hang() {
        let m = GraphModel::build(Graph {
            nodes: vec![node("x", Some("gone"), 0, 0), node("l1", Some("l2"), 0, 0), node("l2", Some("l1"), 0, 0)],
            edges: vec![],
        });
        assert_eq!(m.nodes[0].depth, 0);
        assert!(m.nodes[1].depth > 0);
        assert_eq!(m.nodes.len(), 3);
    }

    #[test]
    fn search_ignores_case_and_accents() {
        assert_eq!(fold("Planificación del Año"), "planificacion del ano");
        assert!(fold("Reunión semanal").contains(&fold("REUNION")));
    }

    #[test]
    fn many_top_level_folders_share_six_colours_and_the_rest_is_other() {
        let mut nodes = Vec::new();
        for i in 0..10 {
            nodes.push(node(&format!("f{i}"), None, 0, 0));
            nodes.push(node(&format!("c{i}"), Some(&format!("f{i}")), 0, 0));
        }
        let m = GraphModel::build(Graph { nodes, edges: vec![] });
        assert_eq!(m.sections.len(), SECTION_COLOURS + 1);
        assert_eq!(m.sections.last().unwrap().name, folio_i18n::tr!("views-graph-other-section"));
        assert_eq!(m.sections.last().unwrap().count, 8);
    }
}
