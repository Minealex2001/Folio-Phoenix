//! Discounts (docs/PLAN_FOLIO_CLOUD.md, C9): what each one takes off, which one wins, and what the website may announce.
//!
//! They never add up: the one that saves the most in the first 12 months wins and, if two tie, in 36. What is struck out is
//! the lowest price of the 30 days before the discount, other discounts included (Directive 98/6/EC, article 6a): a
//! discount that is no lower than that is a price, not an offer.

use serde::{Deserialize, Serialize};

use crate::admin::db::DAY_MS;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Every {
    Month,
    Year,
    /// A licence: paid once.
    Once,
}

impl Every {
    pub fn text(self) -> &'static str {
        match self {
            Every::Month => "month",
            Every::Year => "year",
            Every::Once => "once",
        }
    }

    pub fn parse(s: &str) -> Option<Every> {
        [Every::Month, Every::Year, Every::Once].into_iter().find(|e| e.text() == s)
    }
}

/// A price as it is, or was, on sale.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Price {
    pub id: String,
    pub plan: String,
    pub every: Every,
    pub cents: i64,
    pub from: i64,
    /// `None`: it is on sale.
    pub until: Option<i64>,
    /// The payment provider's id of it, once somebody has wanted to pay it.
    pub stripe: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Discount {
    pub name: String,
    /// The plans and licences it is for. `None`: everything on sale at each moment.
    pub to: Option<Vec<String>>,
    /// One of the two.
    pub percent: Option<u32>,
    pub cents: Option<i64>,
    /// Only for who writes it. In capitals, without spaces.
    pub code: Option<String>,
    pub from: i64,
    pub until: Option<i64>,
    pub max: Option<u32>,
    pub month: bool,
    pub year: bool,
    /// How many payments it lasts. `None`: all of them.
    pub payments: Option<u32>,
    pub stopped: Option<i64>,
    /// When it was used for the last time it could.
    pub gone: Option<i64>,
    pub uses: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Next,
    On,
    Out,
    Stopped,
    Over,
}

impl Discount {
    pub fn state(&self, now: i64) -> State {
        if self.stopped.is_some() {
            State::Stopped
        } else if self.until.is_some_and(|u| u <= now) {
            State::Over
        } else if self.gone.is_some() || self.max.is_some_and(|m| self.uses >= m) {
            State::Out
        } else if self.from > now {
            State::Next
        } else {
            State::On
        }
    }

    pub fn covers(&self, plan: &str, every: Every) -> bool {
        plan != crate::plans::FREE
            && self.to.as_ref().is_none_or(|t| t.iter().any(|p| p == plan))
            && match every {
                Every::Month => self.month,
                Every::Year => self.year,
                Every::Once => true,
            }
    }

    pub fn cut(&self, cents: i64) -> i64 {
        match (self.percent, self.cents) {
            (Some(p), _) => (cents * (100 - i64::from(p.min(100))) + 50) / 100,
            (_, Some(c)) => (cents - c).max(0),
            _ => cents,
        }
    }

    fn end(&self) -> i64 {
        [self.stopped, self.until, self.gone].into_iter().flatten().min().unwrap_or(i64::MAX)
    }

    /// How many of the payments of `every` it lasts (`None`: all).
    pub fn lasts(&self, every: Every) -> Option<u32> {
        if every == Every::Once { Some(1) } else { self.payments }
    }

    /// What is paid in so many months.
    fn cost(&self, every: Every, cents: i64, months: i64) -> i64 {
        let all = match every {
            Every::Month => months,
            Every::Year => months / 12,
            Every::Once => 1,
        };
        let less = self.lasts(every).map_or(all, |n| all.min(i64::from(n)));
        self.cut(cents) * less + cents * (all - less)
    }

    /// Lower is better for who buys.
    fn rank(&self, every: Every, cents: i64) -> (i64, i64) {
        (self.cost(every, cents, 12), self.cost(every, cents, 36))
    }

    /// What is wrong with it, if it cannot be offered.
    pub fn problem(&self) -> Option<&'static str> {
        if self.name.trim().is_empty() || self.name.chars().count() > 40 {
            return Some("name");
        }
        match (self.percent, self.cents) {
            (Some(p), None) if (1..=100).contains(&p) => {}
            (None, Some(c)) if (1..=100_000_000).contains(&c) => {}
            _ => return Some("value"),
        }
        if self.to.as_ref().is_some_and(|t| t.is_empty() || t.len() > 100) {
            return Some("to");
        }
        if self.code.as_ref().is_some_and(|c| !(4..=32).contains(&c.len()) || !c.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-')) {
            return Some("code");
        }
        if self.until.is_some_and(|u| u <= self.from) {
            return Some("until");
        }
        if self.max == Some(0) || self.payments.is_some_and(|n| !(1..=99).contains(&n)) {
            return Some("max");
        }
        None
    }
}

/// The best of `all` for a price now: those without a code, and the one of `code`.
pub fn best<'a>(all: &'a [(String, Discount)], p: &Price, code: Option<&str>, now: i64) -> Option<&'a (String, Discount)> {
    all.iter()
        .filter(|(_, d)| d.state(now) == State::On && d.covers(&p.plan, p.every) && (d.code.is_none() || d.code.as_deref() == code))
        .filter(|(_, d)| d.cut(p.cents) < p.cents)
        .min_by_key(|(_, d)| d.rank(p.every, p.cents))
}

/// What the catalogue says of a discount without a code.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Offer {
    pub amount_cents: i64,
    pub was_cents: Option<i64>,
    pub percent: Option<i64>,
    pub payments: Option<u32>,
    pub until_ms: Option<i64>,
}

pub fn offer(all: &[(String, Discount)], past: &[Price], p: &Price, now: i64) -> Option<Offer> {
    let (id, d) = best(all, p, None, now)?;
    let amount = d.cut(p.cents);
    let was = lowest(all, past, p, id, d);
    let shown = amount < was;
    Some(Offer { amount_cents: amount, was_cents: shown.then_some(was), percent: shown.then(|| (was - amount) * 100 / was), payments: d.lasts(p.every), until_ms: d.until })
}

/// The lowest price in the 30 days before the discount `id` began. Codes are not a price for everybody: they do not count.
pub fn lowest(all: &[(String, Discount)], past: &[Price], p: &Price, id: &str, d: &Discount) -> i64 {
    let (at, since) = (d.from, d.from - 30 * DAY_MS);
    let prices = past.iter().filter(|x| x.plan == p.plan && x.every == p.every && x.from < at && x.until.is_none_or(|u| u > since)).map(|x| x.cents);
    let others = all.iter().filter(|(i, x)| i != id && x.code.is_none() && x.covers(&p.plan, p.every) && x.from < at && x.end() > x.from.max(since)).map(|(_, x)| x.cut(p.cents));
    prices.chain(others).fold(p.cents, i64::min)
}

#[cfg(test)]
mod tests {
    use super::*;

    const D: i64 = DAY_MS;

    fn pct(n: u32, payments: Option<u32>, from: i64) -> Discount {
        Discount { name: "x".into(), percent: Some(n), month: true, year: true, payments, from, ..Default::default() }
    }

    fn price(every: Every, cents: i64) -> Price {
        Price { id: "p".into(), plan: "a".into(), every, cents, from: 0, until: None, stripe: None }
    }

    fn named(v: Vec<Discount>) -> Vec<(String, Discount)> {
        v.into_iter().enumerate().map(|(i, d)| (i.to_string(), d)).collect()
    }

    #[test]
    fn the_one_that_saves_the_most_wins() {
        let now = 100 * D;
        let all = named(vec![pct(50, Some(1), 90 * D), pct(20, None, 90 * D)]);
        // Half of the first month saves less in a year than a fifth of them all.
        assert_eq!(best(&all, &price(Every::Month, 1000), None, now).unwrap().0, "1");
        assert_eq!(best(&all, &price(Every::Year, 10000), None, now).unwrap().0, "0");
        // A code only counts for who writes it.
        let mut code = pct(90, None, 90 * D);
        code.code = Some("ABCD".into());
        let all = named(vec![pct(20, None, 90 * D), code]);
        assert_eq!(best(&all, &price(Every::Year, 10000), None, now).unwrap().0, "0");
        assert_eq!(best(&all, &price(Every::Year, 10000), Some("ABCD"), now).unwrap().0, "1");
        assert_eq!(best(&all, &price(Every::Year, 10000), Some("OTHER"), now).unwrap().0, "0");
    }

    #[test]
    fn states() {
        let now = 100 * D;
        assert_eq!(pct(5, None, 101 * D).state(now), State::Next);
        assert_eq!(pct(5, None, now).state(now), State::On);
        assert_eq!(Discount { until: Some(now), ..pct(5, None, D) }.state(now), State::Over);
        assert_eq!(Discount { max: Some(2), uses: 2, ..pct(5, None, D) }.state(now), State::Out);
        assert_eq!(Discount { stopped: Some(D), ..pct(5, None, D) }.state(now), State::Stopped);
    }

    #[test]
    fn what_is_struck_out_is_the_lowest_of_thirty_days() {
        let now = 100 * D;
        let p = price(Every::Year, 10000);
        let all = named(vec![pct(20, Some(1), 95 * D)]);
        let o = offer(&all, &[p.clone()], &p, now).unwrap();
        assert_eq!((o.amount_cents, o.was_cents, o.percent, o.payments), (8000, Some(10000), Some(20), Some(1)));
        // It was cheaper two weeks before: the percentage is over that.
        let was = Price { cents: 9000, from: 0, until: Some(80 * D), ..p.clone() };
        let o = offer(&all, &[was.clone(), Price { from: 80 * D, ..p.clone() }], &p, now).unwrap();
        assert_eq!((o.was_cents, o.percent), (Some(9000), Some(11)));
        // Longer ago does not count.
        let o = offer(&all, &[Price { until: Some(60 * D), ..was }, Price { from: 60 * D, ..p.clone() }], &p, now).unwrap();
        assert_eq!(o.was_cents, Some(10000));
        // Another discount that ended just before and was better: it is not announced as an offer.
        let all = named(vec![pct(20, Some(1), 95 * D), Discount { until: Some(90 * D), ..pct(30, Some(1), 50 * D) }]);
        let o = offer(&all, &[p.clone()], &p, now).unwrap();
        assert_eq!((o.amount_cents, o.was_cents, o.percent), (8000, None, None));
    }

    #[test]
    fn licences_and_amounts() {
        let d = Discount { name: "x".into(), cents: Some(4000), payments: Some(3), ..Default::default() };
        assert!(d.covers("a", Every::Once) && !d.covers("a", Every::Month) && !d.covers("free", Every::Once));
        assert_eq!((d.cut(20000), d.cut(3000), d.lasts(Every::Once)), (16000, 0, Some(1)));
        assert_eq!(d.problem(), None);
        assert_eq!(Discount { percent: Some(5), ..d.clone() }.problem(), Some("value"));
        assert_eq!(Discount { code: Some("ab c".into()), ..d }.problem(), Some("code"));
    }
}
