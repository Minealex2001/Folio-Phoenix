//! The old app's four built-in templates (`canvas_templates.dart`), with its Spanish labels,
//! positions and colours. They are added to what the canvas already has.

use super::{CanvasData, Edge, EdgeStyle, Node, NodeType, ShapeType, new_id};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Template {
    MindMap,
    Flowchart,
    UserJourney,
    Swot,
}

impl Template {
    pub const ALL: [Template; 4] = [Template::MindMap, Template::Flowchart, Template::UserJourney, Template::Swot];
    pub fn label(self) -> &'static str {
        match self {
            Template::MindMap => "Mapa mental",
            Template::Flowchart => "Diagrama de flujo",
            Template::UserJourney => "User journey",
            Template::Swot => "Análisis SWOT",
        }
    }
}

fn text(x: f64, y: f64, w: f64, h: f64, t: &str, color: &str) -> Node {
    let mut n = Node::new(new_id(), NodeType::Text);
    n.x = x;
    n.y = y;
    n.width = w;
    n.height = h;
    n.text = t.into();
    n.color = Some(color.into());
    n
}

fn shape(x: f64, y: f64, w: f64, h: f64, t: &str, s: ShapeType, color: &str) -> Node {
    let mut n = text(x, y, w, h, t, color);
    n.ty = NodeType::Shape;
    n.shape = s;
    n
}

fn arrow(a: &Node, b: &Node, label: &str) -> Edge {
    let mut e = Edge::new(new_id(), a.id.clone(), b.id.clone(), EdgeStyle::Arrow);
    e.label = label.into();
    e
}

/// The nodes and connectors of a template (fresh ids every time).
pub fn template(t: Template) -> CanvasData {
    let mut d = CanvasData::default();
    match t {
        Template::MindMap => {
            let c = text(400., 300., 180., 80., "Tema central", "#FFECB3");
            let kids = [(200., 150., "#C8E6C9"), (620., 150., "#BBDEFB"), (200., 450., "#E1BEE7"), (620., 450., "#FFCCBC")].map(|(x, y, col)| text(x, y, 140., 64., "Rama", col));
            d.edges = kids.iter().map(|k| arrow(&c, k, "")).collect();
            d.nodes.push(c);
            d.nodes.extend(kids);
        }
        Template::Flowchart => {
            let s = shape(380., 80., 160., 72., "Inicio", ShapeType::Ellipse, "#C8E6C9");
            let p = text(360., 200., 200., 72., "Proceso", "#BBDEFB");
            let q = shape(360., 320., 200., 80., "¿Decisión?", ShapeType::Diamond, "#FFF9C4");
            let y = text(620., 330., 160., 64., "Rama sí", "#E1BEE7");
            let e = shape(380., 480., 160., 72., "Fin", ShapeType::Ellipse, "#FFCCBC");
            d.edges = vec![arrow(&s, &p, ""), arrow(&p, &q, ""), arrow(&q, &y, "Sí"), arrow(&q, &e, "No"), arrow(&y, &e, "")];
            d.nodes = vec![s, p, q, y, e];
        }
        Template::UserJourney => {
            let mut prev: Option<Node> = None;
            for (i, label) in ["Descubrimiento", "Consideración", "Compra", "Retención"].into_iter().enumerate() {
                let n = text(120. + 220. * i as f64, 260., 160., 72., label, "#BBDEFB");
                if let Some(p) = &prev {
                    d.edges.push(arrow(p, &n, ""));
                }
                d.nodes.push(n.clone());
                prev = Some(n);
            }
            d.nodes.push(text(200., 120., 520., 56., "User journey", "#FFECB3"));
        }
        Template::Swot => {
            d.nodes = vec![
                text(200., 200., 240., 180., "Fortalezas", "#C8E6C9"),
                text(480., 200., 240., 180., "Debilidades", "#FFCCBC"),
                text(200., 420., 240., 180., "Oportunidades", "#BBDEFB"),
                text(480., 420., 240., 180., "Amenazas", "#E1BEE7"),
                text(300., 80., 320., 56., "Análisis SWOT", "#FFF9C4"),
            ];
        }
    }
    d
}
