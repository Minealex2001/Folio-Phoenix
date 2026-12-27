//! Home on the phone: the same parts as on a computer (`folio_interop::home`) and the weather (`folio_weather`). What is
//! chosen is kept by the app (`Likes.kt`) as text; the text of what is shared is the one the computer writes.

use folio_interop::home::{self, DayCounts, HomeLook, HomePart, Listed, Piece, Target, Wanted};
use folio_store::queries::TaskFilter;
use folio_weather::{Kept, Place, WeatherPrefs};
use serde_json::Value;

use super::*;
use crate::notebook::Notebook;

/// One of its parts.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct HomePiece {
    pub key: String,
    pub name: String,
}

/// A block and where it is.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct HomeThing {
    pub page: String,
    pub block: String,
    pub title: String,
    pub sub: String,
    pub url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct HomeDid {
    /// `None`: it is in the bin.
    pub page: Option<String>,
    pub icon: String,
    pub title: String,
    pub what: String,
    pub at_ms: i64,
}

/// What its parts say of the notebook. Lists nobody wants come empty.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct HomeSeen {
    pub repeats: Vec<HomeThing>,
    pub bookmarks: Vec<HomeThing>,
    pub databases: Vec<HomeThing>,
    pub did: Vec<HomeDid>,
    /// Lines of «Estado de la libreta»: icon and words.
    pub notebook: Vec<Vec<String>>,
}

/// Words of the sentence of the day, and whether they go to the tasks or to the calendar.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DayWords {
    pub text: String,
    pub tasks: bool,
    pub events: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct ClockLook {
    pub twelve: bool,
    pub seconds: bool,
    pub zone: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ClockSaid {
    pub time: String,
    /// Which half of the day, with twelve hours.
    pub half: String,
    pub zone: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct City {
    pub name: String,
    pub sub: String,
    /// What [`weather_set`] takes.
    pub place: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct WeatherChoice {
    pub city: Option<String>,
    pub fahrenheit: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct WeatherDay {
    /// `YYYY-MM-DD`.
    pub day: String,
    pub icon: String,
    pub high: String,
    pub low: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct WeatherNow {
    pub icon: String,
    pub sky: String,
    pub degrees: String,
    pub range: Option<String>,
    pub wind: String,
    pub rain: Option<String>,
    pub days: Vec<WeatherDay>,
    pub credit: String,
    pub credit_url: String,
}

/// `now`: `None`, it could not be known.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct WeatherSeen {
    pub now: Option<WeatherNow>,
    /// Not to be asked again for this long.
    pub wait_ms: i64,
}

/// Those a phone has: its music and its accounts of other services come with them.
fn here(p: HomePart) -> bool {
    !matches!(p, HomePart::Music | HomePart::Links)
}

fn part(key: &str) -> Option<HomePart> {
    HomePart::ALL.into_iter().find(|p| p.key() == key)
}

/// Those of `said` («today next»), by their names.
pub(crate) fn names(said: &str) -> String {
    said.split(' ').filter_map(part).map(|p| p.label()).collect::<Vec<_>>().join(" · ")
}

#[uniffi::export]
pub fn home_pieces() -> Vec<HomePiece> {
    HomePart::ALL.into_iter().filter(|p| here(*p)).map(|p| HomePiece { key: p.key().into(), name: p.label().into() }).collect()
}

/// Those that are true of a phone too: the others speak of shortcuts, of dragging from the tree or of the panel at the side.
const TIPS: [i64; 6] = [1, 2, 4, 7, 8, 10];

/// The tip of `day` (since 1970).
#[uniffi::export]
pub fn home_tip(day: i64) -> String {
    home::tip(TIPS[day.rem_euclid(TIPS.len() as i64) as usize] - 1, &[])
}

/// What Folio brings new: its version and a line for each.
#[uniffi::export]
pub fn home_news() -> Vec<String> {
    let title = folio_i18n::tr!("shell-home-news-title", version = env!("CARGO_PKG_VERSION"));
    std::iter::once(title).chain((1..=4).map(|i| folio_i18n::tr(&format!("shell-home-news-{i}")))).collect()
}

/// Where all of it is told.
#[uniffi::export]
pub fn home_news_page() -> String {
    folio_update::updater::RELEASES_PAGE_URL.into()
}

/// «Hoy tienes 3 tareas y 2 eventos.» `done` and `past`: what is already behind.
#[uniffi::export]
pub fn day_sentence(tasks: u32, events: u32, done: u32, past: u32) -> Vec<DayWords> {
    let c = DayCounts { tasks: tasks as usize, events: events as usize, done: done as usize, past: past as usize, ..Default::default() };
    home::sentence(c)
        .into_iter()
        .map(|p| match p {
            Piece::Text(s) => DayWords { text: s.into(), tasks: false, events: false },
            Piece::Link { label, tail, target } => DayWords { text: format!("{label}{tail}"), tasks: target == Target::Tasks, events: target == Target::Events },
        })
        .collect()
}

fn look(said: &str) -> HomeLook {
    HomeLook::from_json(&serde_json::from_str(said).unwrap_or_default())
}

#[uniffi::export]
pub fn clock_look(said: String) -> ClockLook {
    let l = look(&said);
    ClockLook { twelve: l.twelve, seconds: l.seconds, zone: l.zone }
}

/// `said` with another look; empty, as Folio comes.
#[uniffi::export]
pub fn clock_set(said: String, l: ClockLook) -> String {
    let now = HomeLook { twelve: l.twelve, seconds: l.seconds, zone: l.zone, ..look(&said) };
    if now == HomeLook::default() { String::new() } else { now.to_json().to_string() }
}

#[uniffi::export]
pub fn clock_said(said: String, now_ms: i64, offset_ms: i64) -> ClockSaid {
    let l = look(&said);
    let (time, half) = l.time(now_ms + offset_ms);
    ClockSaid { time, half: half.into(), zone: l.zone.then(|| home::zone(offset_ms)) }
}

fn prefs(said: &str) -> WeatherPrefs {
    WeatherPrefs::from_json(&serde_json::from_str(said).unwrap_or_default())
}

#[uniffi::export]
pub fn weather_choice(said: String) -> WeatherChoice {
    let p = prefs(&said);
    WeatherChoice { city: p.place.map(|p| p.name), fahrenheit: p.fahrenheit }
}

/// `said` with another city (`None`: the same one) and its degrees.
#[uniffi::export]
pub fn weather_set(said: String, place: Option<String>, fahrenheit: bool) -> String {
    let old = prefs(&said);
    let place = place.and_then(|p| Place::from_json(&serde_json::from_str(&p).ok()?)).or(old.place);
    let now = WeatherPrefs { place, fahrenheit };
    if now == WeatherPrefs::default() { String::new() } else { now.to_json().to_string() }
}

#[uniffi::export]
pub fn weather_cities(text: String) -> Vec<City> {
    folio_weather::find(&text, 6).into_iter().map(|p| City { sub: p.whereabouts(), place: p.to_json().to_string(), name: p.name }).collect()
}

fn seen(k: &Kept, p: &WeatherPrefs, now_ms: i64, offset_ms: i64) -> Option<WeatherNow> {
    let deg = |c: f64| folio_weather::degrees(c, p.fahrenheit);
    let now = k.forecast.now(now_ms)?;
    let days = k.forecast.days(now_ms, offset_ms, 5);
    let (wind, unit) = folio_weather::wind(now.wind, p.fahrenheit);
    Some(WeatherNow {
        icon: now.sky.icon().into(),
        sky: folio_i18n::tr(&format!("weather-sky-{}", now.sky.key())),
        degrees: deg(now.degrees),
        range: days.first().map(|d| folio_i18n::tr!("weather-high-low", high = deg(d.high).as_str(), low = deg(d.low).as_str())),
        wind: format!("{wind} {unit}"),
        rain: days.first().filter(|d| d.rain >= 0.1).map(|d| format!("{} mm", folio_i18n::decimal(d.rain, 1))),
        days: days.iter().skip(1).map(|d| WeatherDay { day: folio_core::calendar::date::iso(d.day), icon: d.sky.icon().into(), high: deg(d.high), low: deg(d.low) }).collect(),
        credit: folio_i18n::tr!("weather-credit", who = folio_weather::CREDIT),
        credit_url: folio_weather::CREDIT_URL.into(),
    })
}

#[uniffi::export]
impl Folio {
    /// The weather of the city of `said`: what was kept while it holds, or asking. It may wait for whoever knows, so
    /// it is not called with the notebook's; and only while it is seen.
    pub fn weather(&self, said: String, now_ms: i64, offset_ms: i64) -> WeatherSeen {
        let p = prefs(&said);
        let Some(place) = &p.place else { return WeatherSeen { now: None, wait_ms: i64::MAX } };
        let file = self.0.data.join("weather.json");
        let kept = std::fs::read(&file).ok().and_then(|b| Kept::from_json(&serde_json::from_slice::<Value>(&b).ok()?)).filter(|k| k.place == *place);
        match self.0.rt.block_on(folio_weather::get(place, kept.clone(), now_ms)) {
            Ok(k) => {
                if kept.as_ref() != Some(&k)
                    && let Err(e) = std::fs::write(&file, k.to_json().to_string())
                {
                    folio_log::warn("phone: weather: could not keep the answer", &[("error", folio_log::err(&e))]);
                }
                // (the hour changes meanwhile)
                WeatherSeen { now: seen(&k, &p, now_ms, offset_ms), wait_ms: (k.until() - now_ms).clamp(60_000, 600_000) }
            }
            Err(e) => {
                folio_log::warn("phone: weather: no answer", &[("status", i64::from(e.status).into())]);
                WeatherSeen { now: kept.and_then(|k| seen(&k, &p, now_ms, offset_ms)), wait_ms: e.wait_ms }
            }
        }
    }
}

fn thing(l: Listed) -> HomeThing {
    let title = if l.title.trim().is_empty() { &l.page_title } else { &l.title };
    HomeThing { title: page::plain(title), page: l.page_id, block: l.block_id, sub: l.sub, url: l.url }
}

#[uniffi::export]
impl Notebook {
    /// What those of `parts` say of the notebook. `today`: `YYYY-MM-DD`.
    pub fn home(&self, parts: Vec<String>, today: String) -> Result<HomeSeen> {
        let on = |p: HomePart| parts.iter().any(|k| k == p.key());
        let wanted = Wanted { repeats: on(HomePart::Repeats), bookmarks: on(HomePart::Bookmarks), databases: on(HomePart::Databases) };
        let cloud = crate::notebook::is_linked(self);
        let size = std::fs::metadata(&self.info().db).map_or(0, |m| m.len());
        self.read(|s| {
            let l = home::load(s, wanted, &today)?;
            let all = |v: Vec<Listed>| v.into_iter().map(thing).collect::<Vec<_>>();
            let mut out = HomeSeen { repeats: all(l.repeats), bookmarks: all(l.bookmarks), databases: all(l.databases), ..Default::default() };
            if on(HomePart::Activity) {
                use folio_store::ActivityKind as K;
                for a in s.recent_activity(home::MOST)? {
                    let (icon, what) = match a.kind {
                        K::PageEdited => ("pencil", folio_i18n::tr!("shell-home-did-edit")),
                        K::PageCreated => ("plus", folio_i18n::tr!("shell-home-did-create")),
                        K::PageTrashed => ("trash-2", folio_i18n::tr!("shell-home-did-trash")),
                        K::TaskCompleted => ("circle-check", folio_i18n::tr!("shell-home-did-task")),
                    };
                    let title = a.text.filter(|t| !t.trim().is_empty()).unwrap_or(a.page_title);
                    out.did.push(HomeDid { page: (a.kind != K::PageTrashed).then_some(a.page_id), icon: icon.into(), title: page::plain(&title), what, at_ms: a.ts_ms });
                }
            }
            if on(HomePart::Notebook) {
                let folders = s.count_live_folders()?;
                let done = s.count_tasks(TaskFilter::Done, &today)?;
                let mut line = |icon: &str, words: String| out.notebook.push(vec![icon.into(), words]);
                line("file-text", folio_i18n::tr!("shell-home-notebook-pages", count = s.count_live_pages()? - folders));
                if folders > 0 {
                    line("folder", folio_i18n::tr!("shell-home-notebook-folders", count = folders));
                }
                line("circle-check", folio_i18n::tr!("shell-home-notebook-tasks", count = s.count_tasks(TaskFilter::Open, &today)?));
                if done > 0 {
                    line("check", folio_i18n::tr!("shell-home-notebook-done", count = done));
                }
                line("book-open", folio_interop::drive::size_label(size));
                line("lock", if s.is_encrypted() { folio_i18n::tr!("shell-home-notebook-locked") } else { folio_i18n::tr!("shell-home-notebook-plain") });
                if cloud {
                    line("cloud", folio_i18n::tr!("shell-home-notebook-cloud"));
                }
            }
            Ok(out)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_chosen_is_said_as_on_a_computer() {
        let l = ClockLook { twelve: true, seconds: false, zone: true };
        let said = clock_set(r#"{"columns":2}"#.into(), l);
        assert_eq!(clock_look(said.clone()), l);
        assert_eq!(look(&said).columns, home::Columns::Two);
        assert_eq!(clock_set(String::new(), ClockLook::default()), "");
        assert_eq!(clock_said(said, 13 * 3_600_000, 3_600_000), ClockSaid { time: "2:00".into(), half: "p. m.".into(), zone: Some("UTC+1".into()) });
        let vigo = weather_cities("Vigo".into()).remove(0);
        let said = weather_set(String::new(), Some(vigo.place), false);
        assert_eq!(said, prefs(&said).to_json().to_string());
        assert_eq!(weather_choice(weather_set(said, None, true)), WeatherChoice { city: Some("Vigo".into()), fahrenheit: true });
        assert_eq!(weather_set(String::new(), None, false), "");
    }

    #[test]
    fn a_phone_is_told_only_what_it_has() {
        assert!(home_pieces().iter().all(|p| p.key != "music" && p.key != "links"));
        for d in 0..12 {
            assert!(!home_tip(d).contains('['));
        }
        assert_eq!(names("today what tip"), "Hoy · Consejo del día");
        assert_eq!(day_sentence(1, 2, 0, 0).into_iter().map(|w| w.text).collect::<Vec<_>>().join(" "), "Hoy tienes 1 tarea y 2 eventos.");
        assert_eq!(home_news().len(), 5);
    }
}
