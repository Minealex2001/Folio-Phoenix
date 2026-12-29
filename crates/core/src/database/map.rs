//! The map of a database: what is seen of the world from a point and how near, and the outline of its countries.
//!
//! `data/world.bin` is Natural Earth's 1:50m countries (public domain, naturalearthdata.com) with fewer points: the
//! number of outlines and, of each, that of its points and each one's longitude and latitude, as fractions of 180° and
//! 90° in 16 bits.

use std::sync::OnceLock;

use super::geo::Place;
use super::model::{Database, View};
use super::query::resolve;
use super::value::{Ctx, display};

const DATA: &[u8] = include_bytes!("../../data/world.bin");
/// How wide the world is at zoom 0.
const TILE: f64 = 256.;
pub const FAR: f64 = 0.;
pub const NEAR: f64 = 16.;
/// Where the map of Mercator ends.
const EDGE: f64 = 85.051_13;

/// From degrees to the unit square, north up.
pub fn project(lat: f64, lon: f64) -> (f64, f64) {
    let s = lat.clamp(-EDGE, EDGE).to_radians().sin();
    ((lon + 180.) / 360., 0.5 - ((1. + s) / (1. - s)).ln() / (4. * std::f64::consts::PI))
}

pub fn unproject(x: f64, y: f64) -> (f64, f64) {
    ((std::f64::consts::PI * (1. - 2. * y)).sinh().atan().to_degrees(), x * 360. - 180.)
}

/// The outlines of the countries in the unit square.
pub fn world() -> &'static [Vec<(f32, f32)>] {
    static WORLD: OnceLock<Vec<Vec<(f32, f32)>>> = OnceLock::new();
    WORLD.get_or_init(|| {
        let mut at = DATA.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]));
        let mut next = || at.next().unwrap_or(0);
        let n = next();
        (0..n)
            .map(|_| {
                let of = next();
                (0..of)
                    .map(|_| {
                        let (lon, lat) = (f64::from(next()) / 32767. * 180., f64::from(next()) / 32767. * 90.);
                        let (x, y) = project(lat, lon);
                        (x as f32, y as f32)
                    })
                    .collect()
            })
            .collect()
    })
}

/// What is seen: its middle, in the unit square, and how near.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
}

impl Camera {
    /// All these places in a map of this size, with room around.
    pub fn fit(places: &[(f64, f64)], w: f64, h: f64) -> Self {
        let at: Vec<(f64, f64)> = places.iter().map(|p| project(p.0, p.1)).collect();
        let Some(first) = at.first() else { return Self { x: 0.5, y: 0.42, zoom: (w / TILE).log2().clamp(FAR, 2.) } };
        let (a, b) = at.iter().fold((*first, *first), |(a, b), p| ((a.0.min(p.0), a.1.min(p.1)), (b.0.max(p.0), b.1.max(p.1))));
        let near = |span: f64, room: f64| if span <= 0. { 9. } else { ((room - 90.).max(40.) / TILE / span).log2() };
        Self { x: (a.0 + b.0) / 2., y: (a.1 + b.1) / 2., zoom: near(b.0 - a.0, w).min(near(b.1 - a.1, h)).clamp(FAR, 9.) }
    }

    /// Pixels across the whole world.
    pub fn scale(self) -> f64 {
        TILE * 2f64.powf(self.zoom)
    }

    /// Where a point of the unit square is in a map of this size.
    pub fn at(self, p: (f64, f64), w: f64, h: f64) -> (f64, f64) {
        let s = self.scale();
        ((p.0 - self.x) * s + w / 2., (p.1 - self.y) * s + h / 2.)
    }

    /// Dragged by so many pixels.
    pub fn moved(self, dx: f64, dy: f64) -> Self {
        let s = self.scale();
        Self { x: (self.x - dx / s).clamp(0., 1.), y: (self.y - dy / s).clamp(0., 1.), ..self }
    }

    /// Nearer or farther, with what is under a point of the map staying there.
    pub fn zoomed(self, by: f64, at: (f64, f64), w: f64, h: f64) -> Self {
        let zoom = (self.zoom + by).clamp(FAR, NEAR);
        let (dx, dy) = (at.0 - w / 2., at.1 - h / 2.);
        let (s, n) = (self.scale(), Self { zoom, ..self }.scale());
        Self { x: (self.x + dx / s - dx / n).clamp(0., 1.), y: (self.y + dy / s - dy / n).clamp(0., 1.), zoom }
    }

    /// The south-west and the north-east of what is seen, in degrees.
    pub fn bounds(self, w: f64, h: f64) -> ((f64, f64), (f64, f64)) {
        let s = self.scale();
        (unproject((self.x - w / 2. / s).max(0.), (self.y + h / 2. / s).min(1.)), unproject((self.x + w / 2. / s).min(1.), (self.y - h / 2. / s).max(0.)))
    }

    /// The outlines that are seen, as points of a map of this size.
    pub fn outlines(self, w: f64, h: f64) -> Vec<Vec<(f32, f32)>> {
        let s = self.scale();
        // (what is far outside is brought near: a painter has little patience with great numbers)
        let (ox, oy) = (w / 2. - self.x * s, h / 2. - self.y * s);
        let (fw, fh) = (w * 2., h * 2.);
        world()
            .iter()
            .filter_map(|r| {
                let mut out: Vec<(f32, f32)> = Vec::with_capacity(r.len());
                let (mut a, mut b) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
                for p in r {
                    let (x, y) = (f64::from(p.0) * s + ox, f64::from(p.1) * s + oy);
                    (a, b) = ((a.0.min(x), a.1.min(y)), (b.0.max(x), b.1.max(y)));
                    // (points on top of each other are one)
                    if out.last().is_none_or(|l| (f64::from(l.0) - x).abs() + (f64::from(l.1) - y).abs() > 0.7) {
                        out.push((x as f32, y as f32));
                    }
                }
                let seen = b.0 > 0. && a.0 < w && b.1 > 0. && a.1 < h;
                if !seen || out.len() < 3 {
                    return None;
                }
                let out = if a.0 < -fw || b.0 > w + fw || a.1 < -fh || b.1 > h + fh { clip(&out, (-fw, -fh, w + fw, h + fh)) } else { out };
                (out.len() > 2).then_some(out)
            })
            .collect()
    }
}

/// A shape inside of a rectangle (Sutherland and Hodgman).
fn clip(p: &[(f32, f32)], r: (f64, f64, f64, f64)) -> Vec<(f32, f32)> {
    let mut out: Vec<(f64, f64)> = p.iter().map(|p| (f64::from(p.0), f64::from(p.1))).collect();
    for side in 0..4 {
        let inside = |p: (f64, f64)| match side {
            0 => p.0 >= r.0,
            1 => p.1 >= r.1,
            2 => p.0 <= r.2,
            _ => p.1 <= r.3,
        };
        let cut = |a: (f64, f64), b: (f64, f64)| {
            let at = |v: f64, a: f64, b: f64| (v - a) / (b - a);
            let t = match side {
                0 => at(r.0, a.0, b.0),
                1 => at(r.1, a.1, b.1),
                2 => at(r.2, a.0, b.0),
                _ => at(r.3, a.1, b.1),
            };
            (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
        };
        let had = std::mem::take(&mut out);
        for (i, &q) in had.iter().enumerate() {
            let before = had[(i + had.len() - 1) % had.len()];
            if inside(before) != inside(q) {
                out.push(cut(before, q));
            }
            if inside(q) {
                out.push(q);
            }
        }
    }
    out.into_iter().map(|p| (p.0 as f32, p.1 as f32)).collect()
}

/// A row on the map.
#[derive(Clone, Debug, PartialEq)]
pub struct Pin {
    pub row: usize,
    pub place: Place,
}

impl Database {
    /// The rows of a map that say a place, and which of them it is not known where.
    pub fn pins(&self, view: &View, rows: &[usize], ctx: Ctx) -> (Vec<Pin>, Vec<Pin>) {
        let Some(p) = view.map_by.as_deref().and_then(|p| self.property(p)) else { return Default::default() };
        let all = rows.iter().filter_map(|&row| Some(Pin { row, place: Place::parse(&display(&resolve(self, &self.rows[row], p, ctx).ok()?))? }));
        all.partition(|p| p.place.at.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_world_is_where_it_should() {
        assert!(world().len() > 1000);
        // Madrid is inside of some outline, and the middle of the Atlantic of none.
        let inside = |lat: f64, lon: f64| {
            let (x, y) = project(lat, lon);
            world().iter().any(|r| {
                (0..r.len()).filter(|&i| {
                    let ((ax, ay), (bx, by)) = (r[i], r[(i + 1) % r.len()]);
                    let (ax, ay, bx, by) = (ax as f64, ay as f64, bx as f64, by as f64);
                    (ay > y) != (by > y) && x < (bx - ax) * (y - ay) / (by - ay) + ax
                }).count() % 2 == 1
            })
        };
        assert!(inside(40.4, -3.7) && inside(-33.4, -70.6) && !inside(30., -40.));
        let (lat, lon) = unproject(project(40.4, -3.7).0, project(40.4, -3.7).1);
        assert!((lat - 40.4).abs() < 1e-9 && (lon + 3.7).abs() < 1e-9);
    }

    #[test]
    fn what_is_seen() {
        let (w, h) = (600., 400.);
        let places = [(40.4, -3.7), (41.4, 2.2)];
        let c = Camera::fit(&places, w, h);
        for p in places {
            let (x, y) = c.at(project(p.0, p.1), w, h);
            assert!((20. ..=580.).contains(&x) && (20. ..=380.).contains(&y), "{x} {y}");
        }
        // Coming near leaves what is under the pointer where it was.
        let p = project(41.4, 2.2);
        let was = c.at(p, w, h);
        let near = c.zoomed(2., was, w, h);
        let now = near.at(p, w, h);
        assert!((was.0 - now.0).abs() < 1e-6 && (was.1 - now.1).abs() < 1e-6 && near.zoom > c.zoom);
        let m = c.moved(10., 0.).at(p, w, h);
        assert!((m.0 - was.0 - 10.).abs() < 1e-6);
        for z in [0., 5., 16.] {
            let far = 3. * w;
            assert!(Camera { zoom: z, ..c }.outlines(w, h).iter().flatten().all(|p| f64::from(p.0).abs() <= far), "zoom {z}");
        }
    }
}
