//! The weather of a city. The cities are in Folio (GeoNames, CC BY 4.0): looking for one asks nobody. The forecast is of
//! MET Norway (NLOD 2.0 and CC BY 4.0), whose terms this crate keeps (<https://api.met.no/doc/TermsOfService>):
//!
//! - it says which application asks, and where to write to whoever makes it;
//! - at most two decimals of the place (they allow four);
//! - never again before `Expires`, and then only what changed (`If-Modified-Since`); the caller keeps [`Kept`] and asks
//!   only while the weather is on screen;
//! - what they answer about going too fast is obeyed ([`Failed::wait_ms`]);
//! - the credit is on screen: [`CREDIT_URL`].
//!
//! They allow asking from each device while the traffic is moderate (20 requests a second among everybody). With more
//! people than that, a server of Folio's in between.

mod cities;
mod forecast;
mod get;

pub use cities::{Place, find, nearest};
pub use forecast::{Day, Forecast, Hour, Sky};
pub use get::{Failed, Kept, get};
use serde_json::{Value, json};

pub const CREDIT: &str = "MET Norway";
pub const CREDIT_URL: &str = "https://www.met.no/en/free-meteorological-data/Licensing-and-crediting";

/// Where and how, as the person wants it (`homeWeather` in the settings).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WeatherPrefs {
    pub place: Option<Place>,
    pub fahrenheit: bool,
}

impl WeatherPrefs {
    pub fn to_json(&self) -> Value {
        json!({ "place": self.place.as_ref().map(Place::to_json), "fahrenheit": self.fahrenheit })
    }

    pub fn from_json(v: &Value) -> Self {
        Self { place: v.get("place").and_then(Place::from_json), fahrenheit: v.get("fahrenheit").and_then(Value::as_bool).unwrap_or(false) }
    }
}

/// Degrees as the person reads them.
pub fn degrees(celsius: f64, fahrenheit: bool) -> String {
    let d = if fahrenheit { celsius * 1.8 + 32. } else { celsius }.round() as i64;
    if d < 0 { format!("−{}°", -d) } else { format!("{d}°") }
}

/// Wind, of metres a second: `(12, "km/h")`.
pub fn wind(ms: f64, miles: bool) -> (i64, &'static str) {
    if miles { ((ms * 2.236_94).round() as i64, "mph") } else { ((ms * 3.6).round() as i64, "km/h") }
}

#[cfg(test)]
mod tests {
    #[test]
    fn as_it_is_read() {
        assert_eq!(super::degrees(-3.6, false), "−4°");
        assert_eq!(super::degrees(-0.4, false), "0°");
        assert_eq!(super::degrees(20., true), "68°");
        assert_eq!(super::wind(10., false), (36, "km/h"));
        assert_eq!(super::wind(10., true), (22, "mph"));
    }
}
