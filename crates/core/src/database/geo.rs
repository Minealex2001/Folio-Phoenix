//! Places: how a cell keeps one, and the map they are seen on.

/// A place: its name and, if it is known, where it is. Kept as a `geo:` address (RFC 5870) with its name:
/// `geo:39.47,-0.37?q=Valencia`; without where, only the name.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    /// Latitude and longitude, in degrees.
    pub at: Option<(f64, f64)>,
}

fn escape(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |i: usize| b.get(i).and_then(|c| (*c as char).to_digit(16));
        match (b[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(x), Some(y)) => {
                out.push((x * 16 + y) as u8);
                i += 3;
            }
            (c, ..) => {
                out.push(if c == b'+' { b' ' } else { c });
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl Place {
    pub fn new(name: &str, at: Option<(f64, f64)>) -> Self {
        Self { name: name.trim().to_string(), at: at.filter(|(lat, lon)| lat.abs() <= 90. && lon.abs() <= 180.) }
    }

    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        if s.is_empty() {
            return None;
        }
        let Some(rest) = s.strip_prefix("geo:") else { return Some(Self::typed(s)) };
        let (at, q) = rest.split_once('?').unwrap_or((rest, ""));
        let name = q.split('&').find_map(|q| q.strip_prefix("q=")).map(unescape).unwrap_or_default();
        Some(Self::new(&name, numbers(at.split(';').next()?)))
    }

    /// What someone types: `39.47, -0.37` is a point.
    pub fn typed(s: &str) -> Self {
        match numbers(s) {
            Some(at) => Self::new("", Some(at)),
            None => Self::new(s, None),
        }
    }

    pub fn encode(&self) -> String {
        match self.at {
            None => self.name.clone(),
            Some((lat, lon)) if self.name.is_empty() => format!("geo:{lat},{lon}"),
            Some((lat, lon)) => format!("geo:{lat},{lon}?q={}", escape(&self.name)),
        }
    }

    /// As it is read.
    pub fn label(&self) -> String {
        match self.at {
            Some((lat, lon)) if self.name.is_empty() => format!("{lat:.5}, {lon:.5}"),
            _ => self.name.clone(),
        }
    }

    /// Its page in OpenStreetMap.
    pub fn url(&self) -> String {
        match self.at {
            Some((lat, lon)) => format!("https://www.openstreetmap.org/?mlat={lat}&mlon={lon}#map=15/{lat}/{lon}"),
            None => format!("https://www.openstreetmap.org/search?query={}", escape(&self.name)),
        }
    }
}

fn numbers(s: &str) -> Option<(f64, f64)> {
    let (a, b) = s.split_once(',')?;
    let (lat, lon): (f64, f64) = (a.trim().parse().ok()?, b.split(',').next()?.trim().parse().ok()?);
    (lat.is_finite() && lon.is_finite() && lat.abs() <= 90. && lon.abs() <= 180.).then_some((lat, lon))
}
