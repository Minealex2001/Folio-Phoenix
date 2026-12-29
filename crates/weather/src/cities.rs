//! The cities, by their name in any of Folio's languages (`tools/weather/cities.py`).

use std::io::Read;
use std::sync::OnceLock;

use folio_core::fold;
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    pub region: String,
    /// `ES`.
    pub country: String,
    pub lat: f64,
    pub lon: f64,
    pub metres: Option<i64>,
}

// (its numbers are always of a list or of `from_json`: never NaN)
impl Eq for Place {}

impl Place {
    /// «Comunidad Valenciana, ES».
    pub fn whereabouts(&self) -> String {
        if self.region.is_empty() || self.region == self.name { self.country.clone() } else { format!("{}, {}", self.region, self.country) }
    }

    /// «Valencia, Comunidad Valenciana, ES»: one of a list, on a line of its own.
    pub fn whole(&self) -> String {
        format!("{}, {}", self.name, self.whereabouts())
    }

    pub fn to_json(&self) -> Value {
        json!({ "name": self.name, "region": self.region, "country": self.country, "lat": self.lat, "lon": self.lon, "metres": self.metres })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let text = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let at = |k: &str, most: f64| v.get(k).and_then(Value::as_f64).filter(|x| x.abs() <= most);
        Some(Self { name: Some(text("name")).filter(|n| !n.trim().is_empty())?, region: text("region"), country: text("country"), lat: at("lat", 90.)?, lon: at("lon", 180.)?, metres: v.get("metres").and_then(Value::as_i64) })
    }
}

/// The list as it is written, and the names of each line ready to be compared.
fn list() -> &'static (String, String) {
    static L: OnceLock<(String, String)> = OnceLock::new();
    L.get_or_init(|| {
        let mut t = String::new();
        let _ = flate2::read::DeflateDecoder::new(&include_bytes!("../data/cities.bin")[..]).read_to_string(&mut t);
        let names = t.lines().map(|l| fold(l.splitn(3, '\t').take(2).collect::<Vec<_>>().join("|").as_str())).collect::<Vec<_>>().join("\n");
        (t, names)
    })
}

/// Those whose name starts with `text`, the whole name first, then the most populated. The first time it takes a moment.
/// «Valencia, ve»: what goes after the comma is of its region or country.
pub fn find(text: &str, most: usize) -> Vec<Place> {
    let text = fold(text);
    let (want, side) = text.split_once(',').unwrap_or((&text, ""));
    let (want, side) = (want.trim(), side.trim());
    if want.chars().count() < 2 {
        return Vec::new();
    }
    let (all, names) = list();
    let mut hits: Vec<(u8, usize, usize)> = Vec::new();
    for (i, line) in names.lines().enumerate() {
        if !line.contains(want) {
            continue;
        }
        // How well each of its names goes: the whole, its beginning, that of one of its words.
        let best = line.split('|').enumerate().filter(|(_, n)| !n.is_empty()).filter_map(|(j, n)| {
            let word = |at: usize| at == 0 || !n[..at].ends_with(char::is_alphanumeric);
            let how = if n == want { 0 } else if n.starts_with(want) { 1 } else if n.match_indices(want).any(|(at, _)| word(at)) { 2 } else { return None };
            Some((how, j))
        });
        if let Some((how, j)) = best.min() {
            hits.push((how, i, j));
        }
    }
    hits.sort();
    let mut lines = Vec::new();
    if !hits.is_empty() {
        lines = all.lines().collect();
    }
    let mut out: Vec<Place> = Vec::new();
    for (_, i, j) in hits {
        let Some(p) = lines.get(i).and_then(|l| read(l, j)) else { continue };
        let there = side.is_empty() || fold(&p.region).starts_with(side) || fold(&p.country) == side;
        // (two that read the same: the bigger, which comes first)
        if there && !out.iter().any(|o| (&o.name, &o.region, &o.country) == (&p.name, &p.region, &p.country)) {
            out.push(p);
            if out.len() == most {
                break;
            }
        }
    }
    out
}

/// How far the nearest city may be, in kilometres.
const FAR: f64 = 100.;

/// The city of the list nearest to a place, by the name it has in the language of the interface or its own. Nobody is
/// asked. `None`: there is none in a hundred kilometres, or that is no place.
pub fn nearest(lat: f64, lon: f64) -> Option<Place> {
    if !(lat.abs() <= 90. && lon.abs() <= 180.) {
        return None;
    }
    let far = |line: &str| -> Option<f64> {
        let mut c = line.rsplit('\t').skip(1);
        let (x, y) = (c.next()?.parse::<f64>().ok()?, c.next()?.parse::<f64>().ok()?);
        if (y - lat).abs() > FAR / 111. {
            return None;
        }
        // The shortest way round, on a sphere.
        let (a, b, d) = (y.to_radians(), lat.to_radians(), (x - lon).to_radians());
        let h = ((a - b) / 2.).sin().powi(2) + a.cos() * b.cos() * (d / 2.).sin().powi(2);
        Some(2. * 6371. * h.sqrt().min(1.).asin())
    };
    let (_, line) = list().0.lines().filter_map(|l| Some((far(l)?, l))).filter(|(d, _)| *d <= FAR).min_by(|a, b| a.0.total_cmp(&b.0))?;
    read(line, 0)
}

/// A line, called by its `j`th name.
fn read(line: &str, j: usize) -> Option<Place> {
    let c: Vec<&str> = line.split('\t').collect();
    let [name, others, region, country, lat, lon, metres] = c[..] else { return None };
    let name = if j == 0 { name } else { others.split('|').nth(j - 1).unwrap_or(name) };
    Some(Place { name: name.into(), region: region.into(), country: country.into(), lat: lat.parse().ok()?, lon: lon.parse().ok()?, metres: metres.parse().ok() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_city_is_told_with_its_name() {
        let p = &find("sevilla", 1)[0];
        assert!(p.whole().starts_with("Sevilla, ") && p.whole().ends_with(", ES"), "{}", p.whole());
    }

    #[test]
    fn the_nearest_city() {
        let at = |lat, lon| nearest(lat, lon).map(|p| (p.name, p.country)).unwrap_or_default();
        let is = |n: &str, c: &str| (n.to_string(), c.to_string());
        assert_eq!(at(41.65, -0.89), is("Zaragoza", "ES"));
        assert_eq!(at(42.24, -8.72), is("Vigo", "ES"));
        assert_eq!(at(-33.87, 151.21), is("Sydney", "AU"));
        // Across the line where the days change.
        assert_eq!(nearest(-16.8, -179.99).map(|p| p.country), nearest(-16.8, 179.99).map(|p| p.country));
        assert!(nearest(0., -30.).is_none(), "the middle of the ocean");
        assert!(nearest(f64::NAN, 0.).is_none() && nearest(91., 0.).is_none());
    }

    #[test]
    fn a_city_by_any_of_its_names() {
        let first = |t: &str| find(t, 5).into_iter().next().map(|p| (p.name, p.country)).unwrap_or_default();
        let is = |n: &str, c: &str| (n.to_string(), c.to_string());
        assert_eq!(first("madrid"), is("Madrid", "ES"));
        assert_eq!(first("Londres"), is("Londres", "GB"));
        assert_eq!(first("nueva york"), is("Nueva York", "US"));
        assert_eq!(first("málaga"), is("Málaga", "ES"));
        assert_eq!(first("Donos"), is("Donostia / San Sebastián", "ES"));
        assert_eq!(first("Valencia, ve"), is("Valencia", "VE"));
        assert!(find("x", 5).is_empty() && find("  ", 5).is_empty() && find("zzqqx", 5).is_empty());
        assert_eq!(find("san", 7).len(), 7);
        let p = find("Sevilla", 1).remove(0);
        assert!((p.lat - 37.38).abs() < 0.1 && (p.lon + 5.97).abs() < 0.1, "{p:?}");
        assert_eq!(Place::from_json(&p.to_json()), Some(p));
        assert_eq!(Place::from_json(&json!({ "name": "x", "lat": 200, "lon": 0 })), None);
    }
}
