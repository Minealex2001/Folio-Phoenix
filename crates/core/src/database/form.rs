//! A form: a view that asks for the properties, one under the other. Each time it is sent there is a row more.

use serde_json::{Map, Value};

use super::model::{Database, PropType, Property, View};
use super::value::{is_empty_value, sanitize};

/// How a form is. Without fields, it asks for everything that can be written.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Form {
    pub title: String,
    pub intro: String,
    /// What it says once sent.
    pub thanks: String,
    pub fields: Vec<Field>,
    /// It takes no more answers.
    pub closed: bool,
    extra: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub prop: String,
    /// The question, if it is not the name of the property.
    pub ask: String,
    pub help: String,
    pub must: bool,
    extra: Map<String, Value>,
}

impl Field {
    pub fn new(prop: &str) -> Self {
        Self { prop: prop.into(), ask: String::new(), help: String::new(), must: false, extra: Map::new() }
    }
}

/// Whether a form can ask for it.
pub fn asks(ty: PropType) -> bool {
    !ty.is_fixed() && ty != PropType::AiGenerated
}

fn text(m: &mut Map<String, Value>, k: &str) -> String {
    m.remove(k).and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
}

fn put(m: &mut Map<String, Value>, k: &str, v: &str) {
    if !v.is_empty() {
        m.insert(k.into(), v.into());
    }
}

impl Form {
    pub(super) fn from_json(v: Option<&Value>) -> Self {
        let Some(mut m) = v.and_then(Value::as_object).cloned() else { return Self::default() };
        let fields = m.remove("fields").and_then(|f| f.as_array().cloned()).unwrap_or_default();
        let field = |v: Value| {
            let mut m = v.as_object()?.clone();
            let prop = m.remove("property")?.as_str()?.to_string();
            Some(Field { prop, ask: text(&mut m, "ask"), help: text(&mut m, "help"), must: m.remove("required") == Some(true.into()), extra: m })
        };
        Self {
            title: text(&mut m, "title"),
            intro: text(&mut m, "intro"),
            thanks: text(&mut m, "thanks"),
            closed: m.remove("closed") == Some(true.into()),
            fields: fields.into_iter().filter_map(field).collect(),
            extra: m,
        }
    }

    pub(super) fn to_json(&self) -> Option<Value> {
        if *self == Self::default() {
            return None;
        }
        let mut m = self.extra.clone();
        put(&mut m, "title", &self.title);
        put(&mut m, "intro", &self.intro);
        put(&mut m, "thanks", &self.thanks);
        if self.closed {
            m.insert("closed".into(), true.into());
        }
        if !self.fields.is_empty() {
            let one = |f: &Field| {
                let mut m = f.extra.clone();
                m.insert("property".into(), f.prop.clone().into());
                put(&mut m, "ask", &f.ask);
                put(&mut m, "help", &f.help);
                if f.must {
                    m.insert("required".into(), true.into());
                }
                Value::Object(m)
            };
            m.insert("fields".into(), self.fields.iter().map(one).collect());
        }
        Some(Value::Object(m))
    }
}

/// One thing a form asks.
#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub prop: Property,
    pub ask: String,
    pub help: String,
    pub must: bool,
}

impl Database {
    /// What the form of a view asks, in order.
    pub fn questions(&self, view: &View) -> Vec<Question> {
        let of = |f: &Field| {
            let p = self.property(&f.prop).filter(|p| asks(p.ty))?;
            Some(Question { prop: p.clone(), ask: if f.ask.trim().is_empty() { p.name.clone() } else { f.ask.clone() }, help: f.help.clone(), must: f.must })
        };
        if view.form.fields.is_empty() { self.visible_properties(view).iter().filter_map(|p| of(&Field::new(&p.id))).collect() } else { view.form.fields.iter().filter_map(of).collect() }
    }

    /// The fields of a form, written out to be changed.
    pub fn form_fields(&mut self, view: &str) -> Option<&mut Vec<Field>> {
        let v = self.view(view)?;
        let all: Vec<Field> = if v.form.fields.is_empty() { self.questions(v).iter().map(|q| Field::new(&q.prop.id)).collect() } else { Vec::new() };
        let v = self.view_mut(view)?;
        if v.form.fields.is_empty() {
            v.form.fields = all;
        }
        Some(&mut v.form.fields)
    }

    /// A row more with these answers. `Err`: the properties that must have one and do not.
    pub fn answer(&mut self, view: &str, answers: &Map<String, Value>) -> Result<String, Vec<String>> {
        let Some(v) = self.view(view) else { return Err(Vec::new()) };
        let qs = self.questions(v);
        let empty = |q: &Question| match sanitize(&q.prop, answers.get(&q.prop.id)) {
            Value::Bool(b) => !b,
            v => is_empty_value(&v),
        };
        let missing: Vec<String> = qs.iter().filter(|q| q.must && empty(q)).map(|q| q.prop.id.clone()).collect();
        if !missing.is_empty() {
            return Err(missing);
        }
        let values: Vec<(&str, Value)> = qs.iter().filter_map(|q| Some((q.prop.id.as_str(), answers.get(&q.prop.id)?.clone()))).collect();
        Ok(self.add_row_with(&values))
    }
}
