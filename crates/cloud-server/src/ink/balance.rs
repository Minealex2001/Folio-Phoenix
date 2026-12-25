//! Which provider answers: the first that can, or among several by their weight; and which rest for a while because
//! they failed. Only in memory: a server that starts again tries everybody again.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};

use folio_cloud_proto::ink::{No, Place};

use super::{Model, Provider, Route, Setup};

/// The first rest of who fails; each one after is twice as long.
const REST: Duration = Duration::from_secs(30);
const LONGEST: Duration = Duration::from_secs(600);
/// How long a conversation is remembered: about what the providers keep what they read.
const TALK: Duration = Duration::from_secs(3600);
const TALKS: usize = 20_000;

#[derive(Default)]
pub(crate) struct Live {
    /// By route (`provider/model`) or key (`provider#key`): how many times in a row, and until when.
    rests: HashMap<String, (u32, Instant)>,
    /// Who answered each conversation last.
    talks: HashMap<String, (String, Instant)>,
    turns: HashMap<String, usize>,
    /// Answers being written, by account.
    pub now: HashMap<folio_cloud_proto::Uuid, u32>,
}

pub(crate) fn route_id(r: &Route) -> String {
    format!("{}/{}", r.provider, r.model)
}

pub(crate) fn key_id(provider: &str, key: &str) -> String {
    format!("{provider}#{key}")
}

/// What decides who may answer one question.
pub(crate) struct Wants<'a> {
    pub talk: &'a str,
    pub eu: bool,
    pub allow: &'a [String],
    /// What each provider cost this month.
    pub spent: &'a [(String, i64, u32)],
}

impl Live {
    pub fn rests(&self, id: &str, now: Instant) -> bool {
        self.back_in(id, now).is_some()
    }

    /// Seconds until it is tried again.
    pub fn back_in(&self, id: &str, now: Instant) -> Option<u64> {
        self.rests.get(id).filter(|(_, until)| *until > now).map(|(_, until)| (*until - now).as_secs() + 1)
    }

    pub fn failed(&mut self, id: &str, now: Instant) {
        let n = self.rests.get(id).map_or(0, |r| r.0);
        self.rests.insert(id.into(), (n.saturating_add(1), now + REST.saturating_mul(1 << n.min(8)).min(LONGEST)));
    }

    pub fn worked(&mut self, talk: &str, route: &str, key: Option<&str>, now: Instant) {
        self.rests.remove(route);
        if let Some(k) = key {
            self.rests.remove(k);
        }
        if self.talks.len() >= TALKS {
            self.talks.retain(|_, (_, at)| now.duration_since(*at) < TALK);
            if self.talks.len() >= TALKS {
                self.talks.clear();
            }
        }
        self.talks.insert(talk.into(), (route.into(), now));
    }

    /// Forget who was failing: somebody changed something.
    pub fn again(&mut self) {
        self.rests.clear();
    }

    /// Who may answer, in the order they are to be asked; or why nobody can.
    pub fn order<'a>(&self, s: &'a Setup, m: &'a Model, w: &Wants<'_>, now: Instant) -> Result<Vec<(&'a Provider, &'a Route)>, No> {
        let all: Vec<_> = m.routes.iter().filter_map(|r| Some((s.provider(&r.provider).filter(|p| p.ready())?, r))).collect();
        if all.is_empty() {
            return Err(No::Busy);
        }
        let near: Vec<_> = all.into_iter().filter(|(p, _)| !w.eu || p.place != Place::Other).collect();
        if near.is_empty() {
            return Err(No::Eu);
        }
        let mine: Vec<_> = near.into_iter().filter(|(p, _)| w.allow.contains(&p.seal())).collect();
        if mine.is_empty() {
            return Err(No::Allow);
        }
        let mut can: Vec<_> = mine
            .into_iter()
            .filter(|(p, r)| {
                let spent = w.spent.iter().find(|x| x.0 == p.id).map_or(0, |x| x.1);
                !self.rests(&route_id(r), now) && p.cap.is_none_or(|c| spent < c * 10_000)
            })
            .collect();
        if can.is_empty() {
            return Err(No::Busy);
        }
        if m.share {
            // Each conversation draws its own lots, always the same ones (weighted rendezvous hashing).
            let lot = |r: &Route| {
                let mut h = DefaultHasher::new();
                (w.talk, route_id(r)).hash(&mut h);
                let u = (h.finish() as f64 + 1.0) / (u64::MAX as f64 + 2.0);
                -u.ln() / f64::from(r.weight.max(1))
            };
            // Who has no part answers only when nobody else can.
            can.sort_by(|a, b| (a.1.weight == 0).cmp(&(b.1.weight == 0)).then(lot(a.1).total_cmp(&lot(b.1))));
        }
        // Who already read the rest of it goes on.
        if let Some((last, at)) = self.talks.get(w.talk)
            && now.duration_since(*at) < TALK
        {
            can.sort_by_key(|(_, r)| route_id(r) != *last);
        }
        Ok(can)
    }

    /// The provider's keys that can be used, the one whose turn it is first.
    pub fn keys<'a>(&mut self, p: &'a Provider, now: Instant) -> Vec<&'a super::Key> {
        let t = self.turns.entry(p.id.clone()).or_default();
        *t = t.wrapping_add(1);
        let from = if p.keys.is_empty() { 0 } else { *t % p.keys.len() };
        p.keys[from..].iter().chain(&p.keys[..from]).filter(|k| !self.rests(&key_id(&p.id, &k.id), now)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ink::Key;

    fn setup(share: bool) -> Setup {
        let p = |id: &str, place| Provider { id: id.into(), name: id.into(), kind: "compat".into(), url: format!("https://{id}.example"), place, ..Default::default() };
        let r = |p: &str, weight| Route { provider: p.into(), model: "m".into(), weight, ..Default::default() };
        Setup {
            providers: vec![p("a", Place::Eu), p("b", Place::Eu), p("far", Place::Other)],
            models: vec![Model { id: "fast".into(), share, routes: vec![r("a", 3), r("b", 1), r("far", 0)], ..Default::default() }],
            ..Default::default()
        }
    }

    fn who(l: &Live, s: &Setup, talk: &str, eu: bool, now: Instant) -> Result<Vec<String>, No> {
        let allow: Vec<String> = s.providers.iter().map(Provider::seal).collect();
        l.order(s, &s.models[0], &Wants { talk, eu, allow: &allow, spent: &[] }, now).map(|v| v.into_iter().map(|(p, _)| p.id.clone()).collect())
    }

    #[test]
    fn who_fails_rests_longer_each_time_and_the_conversation_stays() {
        let (s, mut l, now) = (setup(false), Live::default(), Instant::now());
        assert_eq!(who(&l, &s, "t", false, now).unwrap(), ["a", "b", "far"]);
        assert_eq!(who(&l, &s, "t", true, now).unwrap(), ["a", "b"]);
        l.failed("a/m", now);
        assert_eq!(who(&l, &s, "t", true, now).unwrap(), ["b"]);
        l.worked("t", "b/m", None, now);
        let later = now + REST + Duration::from_secs(1);
        assert_eq!(who(&l, &s, "t", true, later).unwrap(), ["b", "a"], "it goes on with who read it");
        assert_eq!(who(&l, &s, "other", true, later).unwrap(), ["a", "b"]);
        l.failed("a/m", later);
        assert_eq!(who(&l, &s, "other", true, later + REST + Duration::from_secs(1)).unwrap(), ["b"], "the second rest is longer");
        for _ in 0..40 {
            l.failed("a/m", later);
        }
        assert_eq!(who(&l, &s, "other", true, later + LONGEST).unwrap(), ["a", "b"]);
        l.failed("b/m", later + LONGEST);
        l.failed("a/m", later + LONGEST);
        assert_eq!(who(&l, &s, "t", true, later + LONGEST).unwrap_err(), No::Busy);
    }

    #[test]
    fn shared_by_weight() {
        let (s, l, now) = (setup(true), Live::default(), Instant::now());
        let first = |i: i32| who(&l, &s, &format!("talk {i}"), false, now).unwrap().remove(0);
        let a = (0..4000).filter(|i| first(*i) == "a").count();
        assert!((2800..3200).contains(&a), "three of each four: {a}");
        assert!((0..4000).all(|i| first(i) != "far"), "it has no part");
        assert_eq!(first(7), first(7));
    }

    #[test]
    fn nobody_is_asked_without_leave_nor_above_its_limit() {
        let (mut s, l, now) = (setup(false), Live::default(), Instant::now());
        let old = s.providers[0].seal();
        let ids = |s: &Setup, allow: &[String], spent: &[(String, i64, u32)]| l.order(s, &s.models[0], &Wants { talk: "t", eu: false, allow, spent }, now).map(|v| v.into_iter().map(|(p, _)| p.id.clone()).collect::<Vec<_>>());
        assert_eq!(ids(&s, &[], &[]).unwrap_err(), No::Allow);
        assert_eq!(ids(&s, std::slice::from_ref(&old), &[]).unwrap(), ["a"]);
        // It goes elsewhere now: that is another thing to say yes to.
        s.providers[0].url = "https://elsewhere.example".into();
        assert_eq!(ids(&s, &[old], &[]).unwrap_err(), No::Allow);
        let yes = [s.providers[0].seal(), s.providers[1].seal()];
        s.providers[0].cap = Some(100);
        assert_eq!(ids(&s, &yes, &[("a".into(), 999_999, 1)]).unwrap(), ["a", "b"]);
        assert_eq!(ids(&s, &yes, &[("a".into(), 1_000_000, 1)]).unwrap(), ["b"]);
        s.providers.iter_mut().for_each(|p| p.place = Place::Other);
        let w = Wants { talk: "t", eu: true, allow: &yes, spent: &[] };
        assert_eq!(l.order(&s, &s.models[0], &w, now).unwrap_err(), No::Eu);
    }

    #[test]
    fn keys_take_turns() {
        let k = |id: &str| Key { id: id.into(), ..Default::default() };
        let (mut l, now) = (Live::default(), Instant::now());
        let p = Provider { id: "a".into(), keys: vec![k("1"), k("2")], ..Default::default() };
        let mut first = |l: &mut Live| l.keys(&p, now)[0].id.clone();
        assert_ne!(first(&mut l), first(&mut l));
        l.failed("a#1", now);
        assert!((0..3).all(|_| first(&mut l) == "2"));
    }
}
