//! What MET Norway answers (`locationforecast/2.0/compact`), as it is shown.

use serde_json::Value;

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;

/// How the sky is; `true`, at night.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sky {
    Clear(bool),
    Partly(bool),
    Cloudy,
    Fog,
    Showers,
    Rain,
    Sleet,
    Snow,
    Storm,
}

impl Sky {
    /// Of a code of theirs («lightrainshowersandthunder_day»). One that is not known is a cloudy sky.
    fn of(code: &str) -> Self {
        let night = code.ends_with("_night");
        let c = code.split('_').next().unwrap_or("");
        match c {
            _ if c.contains("thunder") => Self::Storm,
            _ if c.contains("sleet") => Self::Sleet,
            _ if c.contains("snow") => Self::Snow,
            _ if c.contains("showers") || c == "lightrain" => Self::Showers,
            _ if c.contains("rain") => Self::Rain,
            "clearsky" => Self::Clear(night),
            "fair" | "partlycloudy" => Self::Partly(night),
            "fog" => Self::Fog,
            _ => Self::Cloudy,
        }
    }

    /// Of `crates/ui/assets/icons`.
    pub fn icon(self) -> &'static str {
        match self {
            Self::Clear(false) => "sun",
            Self::Clear(true) => "moon",
            Self::Partly(false) => "cloud-sun",
            Self::Partly(true) => "cloud-moon",
            Self::Cloudy => "cloud",
            Self::Fog => "cloud-fog",
            Self::Showers => "cloud-drizzle",
            Self::Rain => "cloud-rain",
            Self::Sleet => "cloud-hail",
            Self::Snow => "cloud-snow",
            Self::Storm => "cloud-lightning",
        }
    }

    /// The end of its `weather-sky-…` text.
    pub fn key(self) -> &'static str {
        match self {
            Self::Clear(_) => "clear",
            Self::Partly(_) => "partly",
            Self::Cloudy => "cloudy",
            Self::Fog => "fog",
            Self::Showers => "showers",
            Self::Rain => "rain",
            Self::Sleet => "sleet",
            Self::Snow => "snow",
            Self::Storm => "storm",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hour {
    pub ms: i64,
    /// Celsius.
    pub degrees: f64,
    /// Metres a second.
    pub wind: f64,
    pub sky: Sky,
    /// Millimetres until the next one.
    pub rain: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Day {
    /// Days since 1970, where the person is.
    pub day: i64,
    pub low: f64,
    pub high: f64,
    pub sky: Sky,
    pub rain: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Forecast(Vec<Hour>);

impl Forecast {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let v: Value = serde_json::from_str(text).ok()?;
        let mut out: Vec<Hour> = Vec::new();
        for s in v.pointer("/properties/timeseries")?.as_array()? {
            let ms = s.get("time").and_then(Value::as_str).and_then(utc);
            let num = |p: &str| s.pointer(p).and_then(Value::as_f64);
            let (Some(ms), Some(degrees)) = (ms, num("/data/instant/details/air_temperature")) else { continue };
            // The shortest stretch it speaks of; the last step has none, and says nothing of the sky.
            let next = ["next_1_hours", "next_6_hours", "next_12_hours"].into_iter().find_map(|k| {
                let n = s.pointer(&format!("/data/{k}"))?;
                Some((Sky::of(n.pointer("/summary/symbol_code")?.as_str()?), n.pointer("/details/precipitation_amount").and_then(Value::as_f64).unwrap_or(0.)))
            });
            let Some((sky, rain)) = next else { continue };
            out.push(Hour { ms, degrees, wind: num("/data/instant/details/wind_speed").unwrap_or(0.), sky, rain });
        }
        out.sort_by_key(|h| h.ms);
        (!out.is_empty()).then_some(Self(out))
    }

    /// The hour `now` is in. `None`: the forecast is of another time.
    pub fn now(&self, now: i64) -> Option<Hour> {
        let i = self.0.partition_point(|h| h.ms <= now).max(1) - 1;
        self.0.get(i).copied().filter(|h| (h.ms - now).abs() < 7 * HOUR)
    }

    /// The hours after `now`, while they come one by one.
    pub fn hours(&self, now: i64, most: usize) -> Vec<Hour> {
        self.0.iter().filter(|h| h.ms > now && h.ms <= now + most as i64 * HOUR).copied().collect()
    }

    /// Today (what is left of it) and the days after, `offset` ms ahead of UTC.
    pub fn days(&self, now: i64, offset: i64, most: usize) -> Vec<Day> {
        let today = (now + offset).div_euclid(DAY);
        let mut out: Vec<(Day, i64)> = Vec::new();
        for h in self.0.iter().filter(|h| h.ms > now - 6 * HOUR) {
            let at = h.ms + offset;
            let day = at.div_euclid(DAY);
            if day < today || day >= today + most as i64 {
                continue;
            }
            // Its sky is that of the middle of the day, or the closest one there is.
            let far = (at.rem_euclid(DAY) - 13 * HOUR).abs();
            match out.last_mut().filter(|d| d.0.day == day) {
                Some((d, best)) => {
                    d.low = d.low.min(h.degrees);
                    d.high = d.high.max(h.degrees);
                    d.rain += h.rain;
                    if far < *best {
                        (d.sky, *best) = (h.sky, far);
                    }
                }
                None => out.push((Day { day, low: h.degrees, high: h.degrees, sky: h.sky, rain: h.rain }, far)),
            }
        }
        out.into_iter().map(|d| d.0).collect()
    }
}

/// «2026-12-26T18:00:00Z».
fn utc(s: &str) -> Option<i64> {
    let (d, t) = s.strip_suffix('Z')?.split_once('T')?;
    let mut t = t.split(':').map(|x| x.parse::<i64>().ok());
    let (h, m) = (t.next()??, t.next()??);
    Some(folio_core::calendar::date::parse_iso(d)? * DAY + h * HOUR + m * 60_000)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    /// `n` hours from `ms`, then every six, warmer until 15:00.
    pub(crate) fn sample(ms: i64, n: i64) -> String {
        let step = |ms: i64, k: &str, code: &str, rain: f64| {
            let h = ms.div_euclid(HOUR).rem_euclid(24);
            let (y, m, d) = folio_core::calendar::date::civil_from_days(ms.div_euclid(DAY));
            let mut data = json!({ "instant": { "details": { "air_temperature": 15. - (h - 15).abs() as f64, "wind_speed": 5. } } });
            if !k.is_empty() {
                data[k] = json!({ "summary": { "symbol_code": code }, "details": { "precipitation_amount": rain } });
            }
            json!({ "time": format!("{y:04}-{m:02}-{d:02}T{h:02}:00:00Z"), "data": data })
        };
        let mut s: Vec<Value> = (0..n).map(|i| step(ms + i * HOUR, "next_1_hours", if i == 0 { "clearsky_night" } else { "lightrainshowers_day" }, 0.5)).collect();
        s.extend((0..8).map(|i| step(ms + (n + i * 6) * HOUR, if i == 7 { "" } else { "next_6_hours" }, "heavysnow", 2.)));
        json!({ "properties": { "timeseries": s } }).to_string()
    }

    #[test]
    fn now_the_hours_and_the_days() {
        let start = 20_000 * DAY + 6 * HOUR;
        let f = Forecast::parse(&sample(start, 36)).unwrap();
        let now = start + HOUR / 2;
        assert_eq!(f.now(now).map(|h| (h.degrees, h.sky)), Some((6., Sky::Clear(true))));
        assert_eq!(f.now(start - 2 * HOUR).map(|h| h.ms), Some(start));
        assert_eq!(f.now(start + 40 * DAY), None);
        assert_eq!(f.hours(now, 5).len(), 5);
        let d = f.days(now, HOUR, 3);
        assert_eq!(d.iter().map(|d| d.day - 20_000).collect::<Vec<_>>(), [0, 1, 2]);
        assert_eq!((d[0].high, d[0].low, d[0].sky), (15., 6., Sky::Showers));
        assert_eq!(d[2].sky, Sky::Snow);
        assert_eq!(Forecast::parse("{}"), None);
        assert_eq!(Forecast::parse(r#"{"properties":{"timeseries":[]}}"#), None);
    }

    #[test]
    fn every_code_of_theirs() {
        for (c, s) in [
            ("fair_day", Sky::Partly(false)),
            ("cloudy", Sky::Cloudy),
            ("fog", Sky::Fog),
            ("heavyrain", Sky::Rain),
            ("lightssnowshowersandthunder_night", Sky::Storm),
            ("sleetshowers_day", Sky::Sleet),
            ("clearsky_polartwilight", Sky::Clear(false)),
            ("something new", Sky::Cloudy),
        ] {
            assert_eq!(Sky::of(c), s, "{c}");
        }
    }
}
