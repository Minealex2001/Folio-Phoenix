//! How each person is written to: the application and, if there was a choice, the number. It is asked once and kept with
//! what the person chose for Quill, the same on all their devices; it is seen and forgotten in Quill's memory.

use folio_core::fold;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Via {
    WhatsApp,
    Sms,
    Telegram,
    /// Any other: the system's «Compartir».
    Share,
}

impl Via {
    pub const ALL: [Via; 4] = [Via::WhatsApp, Via::Sms, Via::Telegram, Via::Share];

    pub fn id(self) -> &'static str {
        match self {
            Self::WhatsApp => "whatsapp",
            Self::Sms => "sms",
            Self::Telegram => "telegram",
            Self::Share => "share",
        }
    }

    pub fn from_id(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.id() == s)
    }

    pub fn label(self) -> String {
        match self {
            Self::WhatsApp => "WhatsApp".into(),
            Self::Sms => "SMS".into(),
            Self::Telegram => "Telegram".into(),
            Self::Share => folio_i18n::tr!("quillcore-reach-other"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reach {
    /// As it is said when asking: «Ana».
    pub name: String,
    pub number: Option<String>,
    pub via: Via,
}

/// What a name is kept by: «El Taller» and «taller» are the same.
pub fn key(name: &str) -> String {
    let f = fold(name);
    let mut w: Vec<&str> = f.split_whitespace().collect();
    if w.len() > 1 && matches!(w[0], "el" | "la" | "los" | "las" | "the" | "mi" | "my" | "o" | "a") {
        w.remove(0);
    }
    w.join(" ").replace('/', " ")
}

impl Reach {
    /// `None`: it has no name.
    pub fn new(name: &str, number: Option<&str>, via: Via) -> Option<Self> {
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        (!key(&name).is_empty()).then(|| Self { name, number: number.map(str::trim).filter(|n| !n.is_empty()).map(str::to_string), via })
    }

    pub fn to_json(&self) -> Value {
        json!({ "name": self.name, "number": self.number, "via": self.via.id() })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        Self::new(v["name"].as_str()?, v["number"].as_str(), Via::from_id(v["via"].as_str()?)?)
    }
}

/// Who `said` is: that name, or the only one of the kept that it is a part of («Ana», of «Ana Ruiz»).
pub fn find<'a>(all: &'a [Reach], said: &str) -> Option<&'a Reach> {
    let k = key(said);
    if k.is_empty() {
        return None;
    }
    if let Some(r) = all.iter().find(|r| key(&r.name) == k) {
        return Some(r);
    }
    let part = |r: &&Reach| {
        let name = key(&r.name);
        let has: Vec<&str> = name.split(' ').collect();
        k.split(' ').all(|w| has.contains(&w))
    };
    let mut hits = all.iter().filter(part);
    hits.next().filter(|_| hits.next().is_none())
}

/// Keep it instead of what was kept of that name.
pub fn put(all: &mut Vec<Reach>, r: Reach) {
    let k = key(&r.name);
    match all.iter_mut().find(|x| key(&x.name) == k) {
        Some(x) => *x = r,
        None => all.push(r),
    }
    all.sort_by_key(|r| key(&r.name));
}

/// Whether it was there.
pub fn forget(all: &mut Vec<Reach>, name: &str) -> bool {
    let (k, n) = (key(name), all.len());
    all.retain(|r| key(&r.name) != k);
    all.len() < n
}

/// Those of a list, without the ones that cannot be read.
pub fn from_json(v: Option<&Value>) -> Vec<Reach> {
    let mut out = Vec::new();
    for r in v.and_then(Value::as_array).into_iter().flatten().filter_map(Reach::from_json) {
        put(&mut out, r);
    }
    out
}

pub fn to_json(all: &[Reach]) -> Value {
    all.iter().map(Reach::to_json).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_person_is_asked_about_once() {
        let mut all = Vec::new();
        let r = |n: &str, num: Option<&str>, v| Reach::new(n, num, v).unwrap();
        put(&mut all, r("Ana Ruiz", Some(" 600 "), Via::WhatsApp));
        put(&mut all, r("El taller", None, Via::Sms));
        assert_eq!(find(&all, "ana").map(|r| r.number.as_deref()), Some(Some("600")));
        assert_eq!(find(&all, "Taller").map(|r| r.via), Some(Via::Sms));
        assert!(find(&all, "An").is_none() && find(&all, "").is_none() && find(&all, "Ana López").is_none());
        // Two of them: it is not known which one.
        put(&mut all, r("Ana López", None, Via::Telegram));
        assert!(find(&all, "Ana").is_none());
        put(&mut all, r("ANA", None, Via::Share));
        assert_eq!(find(&all, "Ana").map(|r| r.via), Some(Via::Share), "the whole name first");
        put(&mut all, r("ana ruiz", None, Via::Sms));
        assert_eq!((all.len(), find(&all, "Ana Ruiz").map(|r| r.via)), (4, Some(Via::Sms)));
        assert_eq!(from_json(Some(&to_json(&all))), all);
        assert!(forget(&mut all, "TALLER") && !forget(&mut all, "taller"));
        assert_eq!(from_json(Some(&json!([{ "name": " ", "via": "sms" }, { "name": "x", "via": "fax" }]))), vec![]);
    }
}
