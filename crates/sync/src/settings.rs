//! The settings the devices of an account share (`folio_cloud_proto::settings`): bringing the document, and putting
//! together what changed here with what changed elsewhere. What each setting is, is the apps'.
//!
//! The last change wins. Two devices that gave the same setting different values, neither knowing of the other, are the
//! only clash: the last one is used, the other goes along in the document, and any device can take it instead.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context as _, Result};
use folio_cloud_proto::Uuid;
use folio_cloud_proto::api::AccountSettings;
use folio_cloud_proto::settings::{self, Item, Said};
use serde::{Deserialize, Serialize};

pub use folio_cloud_proto::settings::Doc;

use crate::account::Account;
use crate::transport::http_status;

/// Before the name of what is a secret. One that is not here is one to bring, never one that was taken away.
pub const SECRET: &str = "key.";

/// What a setting is here.
#[derive(Clone, PartialEq, Eq)]
pub enum Mine {
    /// JSON.
    Is(String),
    /// As Folio comes; or it was here and was taken away.
    Plain,
    /// Something only this computer has (a local model, say): it does not go, and nothing comes over it.
    Held,
}

impl Mine {
    fn text(&self) -> &str {
        match self {
            Mine::Is(v) => v,
            Mine::Plain | Mine::Held => "",
        }
    }
}

pub type Here = BTreeMap<String, Mine>;

/// The value of the document this device has seen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    at_ms: i64,
    device: Uuid,
    /// A digest of what it is here with it. (Not always the same: a value this Folio does not know.)
    here: String,
}

/// What a device keeps about its settings. No values: some are secrets.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub on: bool,
    /// The groups that are not shared from here.
    pub off: BTreeSet<String>,
    /// The groups shared from here at least once.
    pub begun: BTreeSet<String>,
    seen: BTreeMap<String, Seen>,
    /// What changed here and has not gone: a digest of it, and when.
    changed: BTreeMap<String, (String, i64)>,
}

impl Default for Kept {
    fn default() -> Self {
        Kept { on: true, off: BTreeSet::new(), begun: BTreeSet::new(), seen: BTreeMap::new(), changed: BTreeMap::new() }
    }
}

/// What to do when this device had its own values before sharing any.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum First {
    Ask,
    Account,
    Mine,
}

pub struct Who<'a> {
    pub device: Uuid,
    pub name: &'a str,
}

#[derive(Debug, Default)]
pub struct Merged {
    pub doc: Doc,
    /// The document has to go.
    pub changed: bool,
    /// To put here. Empty: as Folio comes, or take it away.
    pub apply: Vec<(String, String)>,
    /// New clashes, found now.
    pub clashes: Vec<String>,
    /// The person has to say whose values are used: nothing else was done.
    pub ask: bool,
}

type Digest<'a> = &'a dyn Fn(&str, &str) -> String;

impl Kept {
    fn changed_here(&self, k: &str, v: &str, digest: Digest) -> bool {
        self.seen.get(k).is_some_and(|s| s.here != digest(k, v))
    }

    /// Note when each thing changed, before anything else: it may be long until there is a connection. Whether there is
    /// something new to keep.
    pub fn stamp(&mut self, here: &Here, now_ms: i64, digest: Digest) -> bool {
        let before = self.changed.clone();
        self.changed.retain(|k, _| here.contains_key(k) || self.seen.contains_key(k));
        for k in here.keys().chain(self.seen.keys()).cloned().collect::<BTreeSet<_>>() {
            let m = here.get(&k);
            if m == Some(&Mine::Held) || (m.is_none() && k.starts_with(SECRET)) {
                continue;
            }
            let v = m.map_or("", Mine::text);
            let news = if self.seen.contains_key(&k) { self.changed_here(&k, v, digest) } else { !v.is_empty() };
            if !news {
                self.changed.remove(&k);
            } else {
                let d = digest(&k, v);
                if self.changed.get(&k).is_none_or(|(was, _)| *was != d) {
                    self.changed.insert(k, (d, now_ms));
                }
            }
        }
        before != self.changed
    }

    /// `here` is now what `doc` says, but for `not`: what changed again meanwhile.
    pub fn note(&mut self, here: &Here, doc: &Doc, knows: &dyn Fn(&str) -> bool, not: &BTreeSet<String>, digest: Digest) {
        for (k, i) in doc.items.iter().filter(|(k, _)| knows(k) && !not.contains(*k)) {
            let m = here.get(k);
            if m == Some(&Mine::Held) {
                continue;
            }
            self.seen.insert(k.clone(), Seen { at_ms: i.now.at_ms, device: i.now.device, here: digest(k, m.map_or("", Mine::text)) });
            self.changed.remove(k);
        }
    }

    /// Forget what was shared of these: next time is the first.
    pub fn forget(&mut self, which: impl Fn(&str) -> bool) {
        self.seen.retain(|k, _| !which(k));
        self.changed.retain(|k, _| !which(k));
    }
}

/// Put together what is here and what the document says. `knows`: what this device shares; the rest of the document is
/// left as it is. `begun`: whether things like this one were shared from here before; `first` is for those that were not.
#[allow(clippy::too_many_arguments)]
pub fn merge(kept: &Kept, here: &Here, doc: &Doc, who: &Who, now_ms: i64, first: First, knows: &dyn Fn(&str) -> bool, begun: &dyn Fn(&str) -> bool, digest: Digest) -> Merged {
    let mut out = Merged { doc: doc.clone(), ..Default::default() };
    let keys: BTreeSet<&String> = here.keys().chain(doc.items.keys()).chain(kept.seen.keys()).filter(|k| knows(k)).collect();
    for k in keys {
        let mine = here.get(k);
        if mine == Some(&Mine::Held) {
            continue;
        }
        let v = mine.map_or("", Mine::text);
        let there = doc.items.get(k);
        // A secret that is not here is only one to bring.
        if mine.is_none() && k.starts_with(SECRET) {
            if let Some(i) = there.filter(|i| !i.now.v.is_empty()) {
                out.apply.push((k.clone(), i.now.v.clone()));
            }
            continue;
        }
        let when = kept.changed.get(k).map_or(now_ms, |c| c.1);
        let say = |at_ms: i64| Said { v: v.to_string(), at_ms, device: who.device, name: who.name.to_string() };
        let Some(i) = there else {
            // Nobody said anything of it (or the server lost it). That it is as Folio comes is also said: another
            // device that starts with its own has to know.
            if !v.is_empty() || (mine.is_some() && !k.starts_with(SECRET)) {
                out.doc.items.insert(k.clone(), Item { now: say(when), other: None });
                out.changed = true;
            }
            continue;
        };
        if i.now.v == v {
            continue;
        }
        let take = |out: &mut Merged| out.apply.push((k.clone(), i.now.v.clone()));
        match kept.seen.get(k) {
            None if v.is_empty() => take(&mut out),
            // (what this device said, and did not hear the answer, is not somebody else's)
            None if !begun(k) && !(first == First::Ask && i.now.device == who.device) => match first {
                First::Ask => return Merged { doc: doc.clone(), ask: true, ..Default::default() },
                First::Account => take(&mut out),
                First::Mine => {
                    out.doc.items.insert(k.clone(), Item { now: say(now_ms.max(i.now.at_ms + 1)), other: None });
                    out.changed = true;
                }
            },
            seen => {
                if seen.is_none() && i.now.v.is_empty() {
                    // It was set here before that was said: nobody chose the other.
                    out.doc.items.insert(k.clone(), Item { now: say(when.max(i.now.at_ms + 1)), other: None });
                    out.changed = true;
                    continue;
                }
                let elsewhere = seen.is_none_or(|s| (s.at_ms, s.device) != (i.now.at_ms, i.now.device));
                let changed = seen.is_none() || kept.changed_here(k, v, digest);
                match (changed, elsewhere && !(changed && i.now.device == who.device)) {
                    (false, false) => {}
                    (false, true) => take(&mut out),
                    (true, false) => {
                        out.doc.items.insert(k.clone(), Item { now: say(when.max(i.now.at_ms + 1)), other: None });
                        out.changed = true;
                    }
                    (true, true) => {
                        let item = if when >= i.now.at_ms {
                            Item { now: say(when.max(i.now.at_ms + 1)), other: Some(i.now.clone()) }
                        } else {
                            take(&mut out);
                            Item { now: i.now.clone(), other: Some(say(when)) }
                        };
                        out.doc.items.insert(k.clone(), item);
                        out.changed = true;
                        out.clashes.push(k.clone());
                    }
                }
            }
        }
    }
    out
}

/// What was taken away leaves no secret behind, whoever had it: that of `of`+id is `secret`+id. Whether there was one.
pub fn tidy(doc: &mut Doc, of: &str, secret: &str) -> bool {
    let gone: Vec<(String, Said)> = doc.items.iter().filter(|(_, i)| i.now.v.is_empty()).filter_map(|(k, i)| Some((format!("{SECRET}{secret}{}", k.strip_prefix(of)?), i.now.clone()))).collect();
    let mut any = false;
    for (k, now) in gone {
        if let Some(i) = doc.items.get_mut(&k).filter(|i| !i.now.v.is_empty() || i.other.is_some()) {
            *i = Item { now, other: None };
            any = true;
        }
    }
    any
}

/// The person said which one of a clash. Whether there was one.
pub fn choose(doc: &mut Doc, k: &str, the_other: bool, who: &Who, now_ms: i64) -> bool {
    let Some(i) = doc.items.get_mut(k) else { return false };
    let Some(other) = i.other.take() else { return false };
    if the_other {
        i.now = Said { v: other.v.clone(), at_ms: now_ms.max(i.now.at_ms + 1), device: who.device, name: who.name.to_string() };
    }
    true
}

impl Account {
    /// The document and its revision. `None`: the server is an older one, without them.
    pub async fn settings(&self) -> Result<Option<(u64, Doc)>> {
        let s: AccountSettings = match self.t.cbor("GET", "/account/settings", None::<&()>, true).await {
            Ok(s) => s,
            Err(e) if http_status(&e) == Some(404) => return Ok(None),
            Err(e) => return Err(e),
        };
        if s.rev == 0 {
            return Ok(Some((0, Doc::default())));
        }
        let open = || Doc::open(&self.keys().ak, self.account, &s.sealed);
        if open().is_err() {
            self.up_to_date().await?;
        }
        Ok(Some((s.rev, open().context("the settings of the account")?)))
    }

    /// Put it over revision `rev`. Its own; `None`: another device was first.
    pub async fn put_settings(&self, rev: u64, doc: &Doc) -> Result<Option<u64>> {
        let sealed = doc.seal(&self.keys().ak, self.account).context("too many settings")?;
        match self.t.cbor("PUT", "/account/settings", Some(&AccountSettings { rev, sealed }), true).await {
            Ok(rev) => Ok(Some(rev)),
            Err(e) if http_status(&e) == Some(409) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn settings_digest(&self, k: &str, v: &str) -> String {
        settings::digest(&self.keys().ak, self.account, k, v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn digest(k: &str, v: &str) -> String {
        format!("{k}={v}")
    }

    struct Dev {
        id: Uuid,
        kept: Kept,
        here: Here,
        first: First,
    }

    impl Dev {
        fn new(n: u8, of: &[(&str, &str)]) -> Dev {
            Dev { id: Uuid::from_bytes([n; 16]), kept: Kept::default(), here: of.iter().map(|(k, v)| (k.to_string(), Mine::Is(v.to_string()))).collect(), first: First::Ask }
        }

        fn set(&mut self, k: &str, v: &str, now: i64) {
            self.here.insert(k.into(), if v.is_empty() { Mine::Plain } else { Mine::Is(v.into()) });
            self.kept.stamp(&self.here, now, &digest);
        }

        fn sync(&mut self, doc: &mut Doc, now: i64) -> Merged {
            let m = merge(&self.kept, &self.here, doc, &Who { device: self.id, name: "x" }, now, self.first, &|k| !k.starts_with("new."), &|_| !self.kept.begun.is_empty(), &digest);
            if !m.ask {
                self.kept.begun.insert("all".into());
                for (k, v) in &m.apply {
                    self.here.insert(k.clone(), if v.is_empty() { Mine::Plain } else { Mine::Is(v.clone()) });
                }
                *doc = m.doc.clone();
                self.kept.note(&self.here, doc, &|k| !k.starts_with("new."), &BTreeSet::new(), &digest);
            }
            m
        }

        fn has(&self, k: &str) -> &str {
            self.here.get(k).map_or("", Mine::text)
        }
    }

    #[test]
    fn changes_go_round_and_only_the_same_one_clashes() {
        let mut doc = Doc::default();
        let (mut a, mut b) = (Dev::new(1, &[("tema", "claro")]), Dev::new(2, &[]));
        assert!(a.sync(&mut doc, 10).changed);
        // A new device takes what there is, without a question.
        let m = b.sync(&mut doc, 11);
        assert!(!m.ask && !m.changed && b.has("tema") == "claro");
        assert!(!a.sync(&mut doc, 12).changed && !b.sync(&mut doc, 12).changed);
        // Different things, at once.
        a.set("tema", "oscuro", 20);
        b.set("letra", "sans", 21);
        a.sync(&mut doc, 22);
        assert!(b.sync(&mut doc, 23).clashes.is_empty());
        a.sync(&mut doc, 24);
        assert_eq!((a.has("letra"), b.has("tema")), ("sans", "oscuro"));
        // The same one: the last change is used, whoever arrives first.
        a.set("tema", "claro", 30);
        b.set("tema", "sistema", 31);
        b.sync(&mut doc, 40);
        assert_eq!(a.sync(&mut doc, 41).clashes, ["tema"]);
        assert_eq!((a.has("tema"), doc.items["tema"].other.as_ref().unwrap().v.as_str()), ("sistema", "claro"));
        b.sync(&mut doc, 42);
        assert!(doc.items["tema"].other.is_some());
        // The person takes the other one.
        assert!(choose(&mut doc, "tema", true, &Who { device: b.id, name: "b" }, 50));
        b.sync(&mut doc, 51);
        a.sync(&mut doc, 52);
        assert_eq!((a.has("tema"), b.has("tema")), ("claro", "claro"));
        assert!(doc.items["tema"].other.is_none() && !choose(&mut doc, "tema", true, &Who { device: b.id, name: "b" }, 53));
        // The same value in both is no clash.
        a.set("tema", "oscuro", 60);
        b.set("tema", "oscuro", 61);
        a.sync(&mut doc, 62);
        assert!(b.sync(&mut doc, 63).clashes.is_empty());
        // A thing nobody had touched, given two values at once.
        a.set("fuente", "14", 64);
        b.set("fuente", "16", 65);
        b.sync(&mut doc, 66);
        assert_eq!(a.sync(&mut doc, 67).clashes, ["fuente"]);
        assert_eq!(a.has("fuente"), "16");
        // Back to how Folio comes.
        a.set("letra", "", 70);
        a.sync(&mut doc, 71);
        b.sync(&mut doc, 72);
        assert_eq!(b.has("letra"), "");
    }

    #[test]
    fn a_device_with_its_own_values_asks_once() {
        for (first, wins) in [(First::Account, "claro"), (First::Mine, "oscuro")] {
            let mut doc = Doc::default();
            let (mut a, mut b) = (Dev::new(1, &[("tema", "claro")]), Dev::new(2, &[("tema", "oscuro"), ("letra", "sans")]));
            a.sync(&mut doc, 10);
            let m = b.sync(&mut doc, 11);
            assert!(m.ask && m.apply.is_empty() && doc.items.len() == 1);
            b.first = first;
            assert!(b.sync(&mut doc, 12).clashes.is_empty());
            b.first = First::Ask;
            assert!(!b.sync(&mut doc, 13).ask);
            a.sync(&mut doc, 14);
            assert_eq!((a.has("tema"), b.has("tema"), a.has("letra")), (wins, wins, "sans"));
        }
    }

    #[test]
    fn what_is_of_this_computer_or_unknown_is_left_alone() {
        let mut doc = Doc::default();
        let (mut a, mut b) = (Dev::new(1, &[("modelo", "nube"), ("key.x", "s"), ("new.y", "1")]), Dev::new(2, &[]));
        b.here.insert("modelo".into(), Mine::Held);
        a.sync(&mut doc, 10);
        assert!(!doc.items.contains_key("new.y"));
        doc.items.insert("new.z".into(), doc.items["modelo"].clone());
        assert!(!b.sync(&mut doc, 11).apply.iter().any(|(k, _)| k == "modelo" || k == "new.z"));
        assert!(!b.sync(&mut doc, 12).changed && doc.items.contains_key("new.z"));
        // A keychain that lost a key does not take it away from the others: it comes again.
        b.here.remove("key.x");
        b.kept.stamp(&b.here, 20, &digest);
        let m = b.sync(&mut doc, 21);
        assert!(!m.changed && m.apply == [("key.x".to_string(), "s".to_string())]);
        // Taken away on purpose, it goes.
        a.set("key.x", "", 30);
        a.sync(&mut doc, 31);
        b.sync(&mut doc, 32);
        assert_eq!(b.has("key.x"), "");
    }

    #[test]
    fn nobody_clashes_with_itself() {
        // What it said arrived, and the answer did not: meanwhile it changed again.
        let mut doc = Doc::default();
        let mut a = Dev::new(1, &[("tema", "claro")]);
        let before = a.kept.clone();
        a.sync(&mut doc, 10);
        a.kept = before.clone();
        a.set("tema", "oscuro", 12);
        let m = a.sync(&mut doc, 13);
        assert!(!m.ask && m.clashes.is_empty());
        assert_eq!((doc.items["tema"].now.v.as_str(), &doc.items["tema"].other), ("oscuro", &None));
        let known = a.kept.clone();
        a.set("tema", "claro", 14);
        a.sync(&mut doc, 15);
        a.kept = known;
        a.set("tema", "sistema", 16);
        assert!(a.sync(&mut doc, 17).clashes.is_empty());
        assert_eq!(doc.items["tema"].now.v, "sistema");
    }

    #[test]
    fn as_folio_comes_is_a_value_too() {
        let mut doc = Doc::default();
        let (mut a, mut b) = (Dev::new(1, &[("letra", "sans")]), Dev::new(2, &[("tema", "claro")]));
        a.here.insert("tema".into(), Mine::Plain);
        a.sync(&mut doc, 10);
        // The other one's differ in what the first never touched: it is asked, and those of the account win.
        assert!(b.sync(&mut doc, 11).ask);
        b.first = First::Account;
        b.sync(&mut doc, 12);
        assert_eq!((b.has("tema"), b.has("letra")), ("", "sans"));
        // Something this Folio learnt to share later, set here long ago: no clash.
        a.here.insert("nuevo".into(), Mine::Plain);
        a.sync(&mut doc, 13);
        b.set("nuevo", "si", 14);
        assert!(b.sync(&mut doc, 15).clashes.is_empty());
        a.sync(&mut doc, 16);
        assert_eq!(a.has("nuevo"), "si");
    }
}
