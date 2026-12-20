//! What changed in a big JSON block text, without reading all of it again.
//!
//! The editor writes a database or a canvas whole on every change. Parsing and comparing 5,000
//! rows each time costs more than a frame, so the parse of the last text written is kept per block
//! (`ParseCache`, a few blocks), with the byte span of every top-level value and of every element of
//! the top-level arrays (`scan`). The next text is scanned (bytes only, no values built), spans are
//! compared byte for byte with the previous text, and only what differs is parsed. If the structure
//! changed (an element added, removed or moved, keys added or reordered, more than a few elements
//! changed), this gives up and the caller parses the whole text.

use std::ops::Range;

use serde_json::{Map, Value};

use super::json;

/// Byte spans of a top-level JSON object: each key's value, and the elements of array values.
#[derive(Clone, Debug)]
pub(crate) struct Spans {
    keys: Vec<(String, Range<usize>, Option<Vec<Range<usize>>>)>,
}

/// A block text and what it reads as.
pub(crate) struct Parsed {
    pub text: String,
    pub value: Map<String, Value>,
    spans: Option<Spans>,
}

/// The last parse of a few blocks' texts.
#[derive(Default)]
pub(crate) struct ParseCache {
    entries: Vec<(String, Parsed)>,
}

impl ParseCache {
    /// The parse of block `block`'s text, if it is `text`.
    pub fn take(&mut self, block: &str, text: &str) -> Option<Parsed> {
        let i = self.entries.iter().position(|(b, _)| b == block)?;
        let (_, p) = self.entries.swap_remove(i);
        (p.text == text).then_some(p)
    }

    pub fn put(&mut self, block: &str, p: Parsed) {
        self.entries.retain(|(b, _)| b != block);
        if self.entries.len() >= 4 {
            self.entries.remove(0);
        }
        self.entries.push((block.to_string(), p));
    }

    pub fn forget(&mut self, block: &str) {
        self.entries.retain(|(b, _)| b != block);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Parse a whole text (a JSON document `json.rs` converts, or `None`).
pub(crate) fn full(text: &str) -> Option<Parsed> {
    let value = json::parse_doc(text)?;
    let spans = scan(text).filter(|s| s.keys.len() == value.len());
    Some(Parsed { text: text.to_string(), value, spans })
}

/// What changed between two texts of one block.
pub(crate) enum Change {
    /// A top-level key's value, whole (its value before).
    Key(String, Option<Value>),
    /// Elements of a top-level array changed in place (index, element before).
    Elems(String, Vec<(usize, Value)>),
}

/// At most this many elements changed for the quick path.
const MAX_CHANGED: usize = 64;

fn id_of(v: &Value) -> Option<&str> {
    v.get("id").and_then(Value::as_str)
}

/// The parse of `new`, given the parse of the text before it, and what changed. `Err` hands the
/// earlier parse back (the structure changed: parse `new` whole).
pub(crate) fn diff(old: Parsed, new: &str) -> Result<(Parsed, Vec<Change>), Parsed> {
    let Some(os) = &old.spans else { return Err(old) };
    let Some(ns) = scan(new) else { return Err(old) };
    if os.keys.len() != ns.keys.len() || os.keys.iter().zip(&ns.keys).any(|(a, b)| a.0 != b.0) {
        return Err(old);
    }
    enum Plan {
        Key(String, Value),
        Elems(String, Vec<(usize, Value)>),
    }
    let mut plans = Vec::new();
    let mut changed = 0;
    for ((k, or, oel), (_, nr, nel)) in os.keys.iter().zip(&ns.keys) {
        if old.text[or.clone()] == new[nr.clone()] {
            continue;
        }
        match (oel, nel) {
            (Some(oel), Some(nel)) if oel.len() == nel.len() => {
                let mut v = Vec::new();
                let arr = old.value.get(k).and_then(Value::as_array);
                for (i, (a, b)) in oel.iter().zip(nel).enumerate() {
                    if old.text[a.clone()] == new[b.clone()] {
                        continue;
                    }
                    changed += 1;
                    if changed > MAX_CHANGED {
                        return Err(old);
                    }
                    let Ok(x) = serde_json::from_str::<Value>(&new[b.clone()]) else { return Err(old) };
                    let before = arr.and_then(|a| a.get(i));
                    if !json::convertible(&x) || before.is_none() || before.and_then(id_of) != id_of(&x) {
                        return Err(old);
                    }
                    v.push((i, x));
                }
                plans.push(Plan::Elems(k.clone(), v));
            }
            _ => {
                changed += 1;
                let Ok(x) = serde_json::from_str::<Value>(&new[nr.clone()]) else { return Err(old) };
                if !json::convertible(&x) {
                    return Err(old);
                }
                plans.push(Plan::Key(k.clone(), x));
            }
        }
    }
    let mut value = old.value;
    let mut changes = Vec::with_capacity(plans.len());
    for p in plans {
        match p {
            Plan::Key(k, x) => {
                let before = value.insert(k.clone(), x);
                changes.push(Change::Key(k, before));
            }
            Plan::Elems(k, v) => {
                let arr = value.get_mut(&k).and_then(Value::as_array_mut).expect("checked above");
                let mut list = Vec::with_capacity(v.len());
                for (i, x) in v {
                    list.push((i, std::mem::replace(&mut arr[i], x)));
                }
                changes.push(Change::Elems(k, list));
            }
        }
    }
    Ok((Parsed { text: new.to_string(), value, spans: Some(ns) }, changes))
}

// ------------------------------------------------------------------ scanning

struct Sc<'a> {
    b: &'a [u8],
    i: usize,
}

impl Sc<'_> {
    fn ws(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\n' | b'\r' | b'\t') {
            self.i += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    fn string(&mut self) -> Option<()> {
        self.i += 1; // the opening quote
        loop {
            match *self.b.get(self.i)? {
                b'"' => {
                    self.i += 1;
                    return Some(());
                }
                b'\\' => self.i += 2,
                _ => self.i += 1,
            }
        }
    }

    fn value(&mut self) -> Option<()> {
        self.ws();
        match self.peek()? {
            b'"' => self.string(),
            b'{' | b'[' => {
                let mut depth = 0usize;
                loop {
                    match *self.b.get(self.i)? {
                        b'"' => {
                            self.string()?;
                            continue;
                        }
                        b'{' | b'[' => depth += 1,
                        b'}' | b']' => {
                            depth -= 1;
                            if depth == 0 {
                                self.i += 1;
                                return Some(());
                            }
                        }
                        _ => {}
                    }
                    self.i += 1;
                }
            }
            _ => {
                let s = self.i;
                while self.i < self.b.len() && !matches!(self.b[self.i], b',' | b'}' | b']' | b' ' | b'\n' | b'\r' | b'\t') {
                    self.i += 1;
                }
                (self.i > s).then_some(())
            }
        }
    }
}

/// Spans of a top-level JSON object (`None`: not one, or a key twice). Does not check the text is
/// valid JSON: callers only use it on text that parsed, or compare its spans byte for byte and
/// parse what differs.
pub(crate) fn scan(text: &str) -> Option<Spans> {
    let mut s = Sc { b: text.as_bytes(), i: 0 };
    s.ws();
    if s.peek()? != b'{' {
        return None;
    }
    s.i += 1;
    let mut keys: Vec<(String, Range<usize>, Option<Vec<Range<usize>>>)> = Vec::new();
    loop {
        s.ws();
        match s.peek()? {
            b'}' => {
                s.i += 1;
                break;
            }
            b'"' => {}
            _ => return None,
        }
        let ks = s.i;
        s.string()?;
        let key: String = serde_json::from_str(&text[ks..s.i]).ok()?;
        if keys.iter().any(|(k, ..)| *k == key) {
            return None;
        }
        s.ws();
        if s.peek()? != b':' {
            return None;
        }
        s.i += 1;
        s.ws();
        let vs = s.i;
        let elems = if s.peek()? == b'[' {
            s.i += 1;
            let mut el = Vec::new();
            loop {
                s.ws();
                if s.peek()? == b']' {
                    s.i += 1;
                    break;
                }
                let es = s.i;
                s.value()?;
                el.push(es..s.i);
                s.ws();
                match s.peek()? {
                    b',' => s.i += 1,
                    b']' => {
                        s.i += 1;
                        break;
                    }
                    _ => return None,
                }
            }
            Some(el)
        } else {
            s.value()?;
            None
        };
        keys.push((key, vs..s.i, elems));
        s.ws();
        match s.peek()? {
            b',' => s.i += 1,
            b'}' => {
                s.i += 1;
                break;
            }
            _ => return None,
        }
    }
    s.ws();
    (s.i == text.len()).then_some(Spans { keys })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_finds_values_and_elements() {
        let t = r#" { "a" : [ {"id":"x","s":"]\"}"} , 2 ,[3]] , "b\"k":{"c":[1]}, "n": -1.5e3 } "#;
        let s = scan(t).unwrap();
        assert_eq!(s.keys.len(), 3);
        let el = s.keys[0].2.as_ref().unwrap();
        let parts: Vec<&str> = el.iter().map(|r| &t[r.clone()]).collect();
        assert_eq!(parts, vec![r#"{"id":"x","s":"]\"}"}"#, "2", "[3]"]);
        assert_eq!(s.keys[1].0, "b\"k");
        assert_eq!(&t[s.keys[2].1.clone()], "-1.5e3");
        assert!(scan(r#"{"a":1,"a":2}"#).is_none());
    }

    #[test]
    fn diff_finds_the_changed_elements() {
        let a = r#"{"rows":[{"id":"1","v":1},{"id":"2","v":2}],"x":1}"#;
        let b = r#"{"rows":[{"id":"1","v":1},{"id":"2","v":3}],"x":2}"#;
        let (p, ch) = diff(full(a).unwrap(), b).ok().unwrap();
        assert_eq!(Value::Object(p.value), serde_json::from_str::<Value>(b).unwrap());
        assert_eq!(ch.len(), 2);
        assert!(matches!(&ch[0], Change::Elems(k, v) if k == "rows" && v.len() == 1 && v[0].0 == 1));
        // An element added: the whole array is compared (with its value before).
        let c = r#"{"rows":[{"id":"1","v":1},{"id":"2","v":2},{"id":"3"}],"x":1}"#;
        let (_, ch) = diff(full(a).unwrap(), c).ok().unwrap();
        assert!(matches!(&ch[..], [Change::Key(k, Some(_))] if k == "rows"));
        // A key added: not the quick path.
        assert!(diff(full(a).unwrap(), r#"{"rows":[],"x":1,"y":2}"#).is_err());
        // An id changed in place: not the quick path either.
        let d = r#"{"rows":[{"id":"1","v":1},{"id":"9","v":2}],"x":1}"#;
        assert!(diff(full(a).unwrap(), d).is_err());
    }
}
