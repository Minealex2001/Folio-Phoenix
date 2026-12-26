//! «El tiempo» in Home: now, today and the next days in a city. The city is written by the person and found in Folio's own
//! list; only then is MET Norway asked, while Home is on screen (`folio_weather`).

use folio_i18n::{tr, tr_static};
use folio_ui::forms::Segmented;
use folio_ui::motion::{Edge, slide_in};
use folio_ui::prelude::*;
use folio_weather::{Failed, Kept, Place, Sky};
use gpui::{AnyElement, App, Context, Entity, EventEmitter, FontWeight, IntoElement, ParentElement, Render, SharedString, Styled, Subscription, Task, Window, div, prelude::*};
use serde_json::{Value, json};
use std::path::PathBuf;

use crate::clock::Clock;
use crate::field::{FieldEvent, TextField};

/// Where and how: of `settings.json`.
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

    fn current(cx: &App) -> Self {
        cx.try_global::<crate::prefs::PrefsGlobal>().map(|g| g.0.home_weather.clone()).unwrap_or_default()
    }
}

pub fn icon(s: Sky) -> IconName {
    match s {
        Sky::Clear(false) => IconName::Sun,
        Sky::Clear(true) => IconName::Moon,
        Sky::Partly(false) => IconName::CloudSun,
        Sky::Partly(true) => IconName::CloudMoon,
        Sky::Cloudy => IconName::Cloud,
        Sky::Fog => IconName::CloudFog,
        Sky::Showers => IconName::CloudDrizzle,
        Sky::Rain => IconName::CloudRain,
        Sky::Sleet => IconName::CloudHail,
        Sky::Snow => IconName::CloudSnow,
        Sky::Storm => IconName::CloudLightning,
    }
}

/// A new choice, to be kept.
pub struct WeatherSet(pub WeatherPrefs);

pub struct WeatherPart {
    /// The last answer is kept here (`weather.json`). `None`: nowhere.
    dir: Option<PathBuf>,
    query: Entity<TextField>,
    _query: Subscription,
    hits: Vec<Place>,
    /// Looked for, and there is none.
    none: bool,
    finding: Option<Task<()>>,
    /// Choosing the city.
    picking: bool,
    kept: Option<Kept>,
    failed: Option<Failed>,
    /// Not to be asked before.
    wait: i64,
    asking: Option<Task<()>>,
    /// It looks again when what it has is old.
    next: Option<Task<()>>,
    epoch: usize,
}

impl EventEmitter<WeatherSet> for WeatherPart {}

impl WeatherPart {
    pub fn new(dir: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| TextField::plain("home-weather-city", &tr!("weather-city"), cx).icon(IconName::Search).compact());
        let sub = cx.subscribe(&query, |this: &mut Self, _, ev: &FieldEvent, cx| match ev {
            FieldEvent::Changed => this.find(cx),
            FieldEvent::Submit => {
                if let Some(p) = this.hits.first().cloned() {
                    this.choose(p, cx)
                }
            }
            FieldEvent::Escape => this.pick(false, cx),
        });
        let file = dir.as_ref().map(|d| d.join("weather.json"));
        let kept = file.and_then(|f| folio_store::fs::read(f).ok()).and_then(|b| serde_json::from_slice::<Value>(&b).ok()).and_then(|v| Kept::from_json(&v));
        Self { dir, query, _query: sub, hits: Vec::new(), none: false, finding: None, picking: false, kept, failed: None, wait: 0, asking: None, next: None, epoch: 0 }
    }

    fn pick(&mut self, on: bool, cx: &mut Context<Self>) {
        self.picking = on;
        self.hits.clear();
        self.none = false;
        self.epoch += 1;
        self.query.update(cx, |q, cx| q.clear(cx));
        cx.notify();
    }

    fn find(&mut self, cx: &mut Context<Self>) {
        let text = self.query.read(cx).value().to_string();
        self.finding = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(120)).await;
            let short = text.trim().chars().count() < 2;
            let hits = cx.background_spawn(async move { folio_weather::find(&text, 6) }).await;
            this.update(cx, |this, cx| {
                this.none = hits.is_empty() && !short;
                this.hits = hits;
                cx.notify();
            })
            .ok();
        }));
    }

    fn choose(&mut self, place: Place, cx: &mut Context<Self>) {
        (self.wait, self.failed, self.asking) = (0, None, None);
        cx.emit(WeatherSet(WeatherPrefs { place: Some(place), ..WeatherPrefs::current(cx) }));
        self.pick(false, cx);
    }

    /// Asks when it is time to. Called while it is drawn, so nobody is asked for what is not seen.
    fn want(&mut self, place: &Place, now: i64, cx: &mut Context<Self>) {
        if self.asking.is_some() || now < self.wait || self.kept.as_ref().is_some_and(|k| k.place == *place && now < k.until()) {
            return;
        }
        let (place, kept) = (place.clone(), self.kept.clone());
        self.asking = Some(cx.spawn(async move |this, cx| {
            let r = crate::threads::job_for("weather", move || async move { folio_weather::get(&place, kept, now).await }).await;
            this.update(cx, |this, cx| {
                this.asking = None;
                match r {
                    Ok(k) => {
                        if let Some(f) = this.dir.as_ref().map(|d| d.join("weather.json"))
                            && let Err(e) = folio_store::fs::write(f, k.to_json().to_string().as_bytes())
                        {
                            crate::diag::error("weather: could not keep the answer", &[("error", crate::diag::err(&e))]);
                        }
                        (this.kept, this.failed) = (Some(k), None);
                        this.epoch += 1;
                    }
                    Err(e) => {
                        crate::diag::warn("weather: no answer", &[("status", i64::from(e.status).into())]);
                        (this.failed, this.wait) = (Some(e), now + e.wait_ms);
                    }
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// Look again in a while: the hour changes, or it can be asked again.
    fn look_again(&mut self, cx: &mut Context<Self>) {
        if self.next.is_none() {
            self.next = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_secs(600)).await;
                this.update(cx, |this, cx| {
                    this.next = None;
                    cx.notify();
                })
                .ok();
            }));
        }
    }

    fn picker(&self, prefs: &WeatherPrefs, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut list = div().flex().flex_col().mx(-t.space_2_5);
        for (i, p) in self.hits.iter().enumerate() {
            let place = p.clone();
            list = list.child(
                crate::home_hero::tabbable(
                    folio_ui::tap(SharedString::from(format!("home-weather-{i}")))
                        .min_h(t.control_lg)
                        .px(t.space_2_5)
                        .flex()
                        .items_center()
                        .gap(t.space_2)
                        .rounded(t.radius_md)
                        .cursor_pointer()
                        .child(Icon::new(IconName::MapPin).size(t.icon_md).color(t.text_muted))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(div().truncate().text_color(t.text_strong).child(p.name.clone()))
                                .child(div().truncate().text_size(t.text_xs).text_color(t.text_muted).child(p.whereabouts())),
                        ),
                    t,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.choose(place.clone(), cx))),
            );
        }
        let units = Segmented::new("home-weather-units", vec![("°C".into(), None), ("°F".into(), None)], usize::from(prefs.fahrenheit)).on_select({
            let (me, prefs) = (cx.entity(), prefs.clone());
            move |i, _, cx| {
                let p = WeatherPrefs { fahrenheit: i == 1, ..prefs.clone() };
                me.update(cx, |_, cx| cx.emit(WeatherSet(p)));
            }
        });
        div()
            .flex()
            .flex_col()
            .gap(t.space_2)
            .child(self.query.clone())
            .child(list)
            .when(self.none, |d| d.child(div().text_size(t.text_sm).text_color(t.text_muted).child(tr!("weather-none"))))
            .child(div().flex().items_center().gap(t.space_2).child(units).when(prefs.place.is_some(), |d| {
                d.child(div().flex_1()).child(Button::new("home-weather-done", tr!("common-done")).ghost().sm().on_click(cx.listener(|this, _, _, cx| this.pick(false, cx))))
            }))
            .into_any_element()
    }

    fn shown(&mut self, place: &Place, prefs: &WeatherPrefs, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let clock = Clock::now();
        self.want(place, clock.now_ms, cx);
        self.look_again(cx);
        let muted = |s: String| div().text_size(t.text_sm).text_color(t.text_muted).child(s);
        let Some((k, now)) = self.kept.as_ref().filter(|k| k.place == *place).and_then(|k| Some((k, k.forecast.now(clock.now_ms)?))) else {
            return match self.failed {
                Some(_) => div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(t.space_2)
                    .child(muted(tr!("weather-failed")))
                    .child(Button::new("home-weather-again", tr!("common-retry")).outline().sm().on_click(cx.listener(|this, _, _, cx| {
                        // (when they said to slow down, not even by hand)
                        if this.failed.is_none_or(|f| !matches!(f.status, 403 | 429)) {
                            this.wait = 0;
                        }
                        cx.notify();
                    })))
                    .into_any_element(),
                None => muted(tr!("common-loading")).into_any_element(),
            };
        };
        let deg = |c: f64| folio_weather::degrees(c, prefs.fahrenheit);
        let days = k.forecast.days(clock.now_ms, clock.offset_ms, 5);
        let (wind, unit) = folio_weather::wind(now.wind, prefs.fahrenheit);
        let sky = folio_i18n::tr(&format!("weather-sky-{}", now.sky.key()));
        let mut col = div().flex().flex_col().gap(t.space_2_5).child(
            div()
                .flex()
                .items_center()
                .gap(t.space_3)
                .child(Icon::new(icon(now.sky)).size(t.text_title * 1.5).color(t.accent))
                .child(div().font_family(t.title_family()).text_size(t.text_title * 1.5).line_height(gpui::relative(1.1)).text_color(t.text_strong).child(deg(now.degrees)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(t.text_strong)
                        .child(sky),
                ),
        );
        let fact = |i: IconName, s: String| div().flex().items_center().gap(t.space_1).child(Icon::new(i).size(t.icon_sm).color(t.text_muted)).child(s);
        col = col.child(
            div()
                .flex()
                .flex_wrap()
                .gap_x(t.space_4)
                .gap_y(t.space_1)
                .text_size(t.text_sm)
                .text_color(t.text)
                .children(days.first().map(|d| tr!("weather-high-low", high = deg(d.high).as_str(), low = deg(d.low).as_str())))
                .child(fact(IconName::Wind, format!("{wind} {unit}")))
                .children(days.first().filter(|d| d.rain >= 0.1).map(|d| fact(IconName::Droplet, format!("{} mm", folio_i18n::decimal(d.rain, 1))))),
        );
        let names = crate::clock::weekday_names_short();
        let mut row = div().flex().justify_between().pt(t.space_2).border_t_1().border_color(t.border);
        for d in days.iter().skip(1) {
            row = row.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(t.space_1)
                    .text_size(t.text_sm)
                    .child(div().text_color(t.text_muted).child(names[crate::clock::weekday(d.day)]))
                    .child(Icon::new(icon(d.sky)).size(t.icon_md).color(t.text))
                    .child(div().text_color(t.text_strong).child(deg(d.high)))
                    .child(div().text_color(t.text_muted).child(deg(d.low))),
            );
        }
        col = col.child(row).child(
            div().flex().child(
                folio_ui::tap("home-weather-credit")
                    .cursor_pointer()
                    .text_size(t.text_xs)
                    .text_color(t.text_faint)
                    .hover(|s| s.text_color(t.text_muted))
                    .child(tr!("weather-credit", who = folio_weather::CREDIT))
                    .on_click(|_, _, cx| crate::kinds::open_url(cx, folio_weather::CREDIT_URL)),
            ),
        );
        col.into_any_element()
    }
}

impl Render for WeatherPart {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let prefs = WeatherPrefs::current(cx);
        let title = prefs.place.as_ref().map_or_else(|| tr_static!("shell-home-part-weather").into(), |p| p.name.clone());
        let head = div()
            .h(t.control_md)
            .flex()
            .items_center()
            .gap(t.space_1)
            .child(div().flex_1().min_w_0().truncate().font_family(t.title_family()).font_weight(FontWeight::SEMIBOLD).text_size(t.text_brand).text_color(t.text_strong).child(title))
            .when(prefs.place.is_some() && !self.picking, |d| d.child(IconButton::new("home-weather-pick", IconName::Pencil).tooltip(tr!("weather-change")).on_click(cx.listener(|this, _, _, cx| this.pick(true, cx)))));
        let body = match prefs.place.clone().filter(|_| !self.picking) {
            Some(p) => self.shown(&p, &prefs, &t, cx),
            None => self.picker(&prefs, &t, cx),
        };
        div().flex().flex_col().gap(t.space_1_5).child(head).child(slide_in(div().child(body), SharedString::from(format!("home-weather-in-{}", self.epoch)), &t, Edge::Top, t.space_1_5, t.motion_slow))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_chosen_is_kept() {
        assert_eq!(WeatherPrefs::from_json(&Value::Null), WeatherPrefs::default());
        let p = WeatherPrefs { place: folio_weather::find("Vigo", 1).pop(), fahrenheit: true };
        assert!(p.place.is_some());
        assert_eq!(WeatherPrefs::from_json(&p.to_json()), p);
    }

    #[test]
    fn every_sky_has_its_words() {
        for l in folio_i18n::Lang::ALL {
            for k in ["clear", "partly", "cloudy", "fog", "showers", "rain", "sleet", "snow", "storm"] {
                let id = format!("weather-sky-{k}");
                assert_ne!(folio_i18n::tr_in(l, &id, None), id);
            }
        }
    }
}
