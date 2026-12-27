//! The properties of a page and its description, as the desktop has them (`folio_interop::props`).

use folio_interop::look::Appearance;
use folio_interop::props::{HeaderMeta, Prop, PropType, Visibility, new_prop, parse_input};
use folio_store::queries::{civil_from_days, iso_date};
use folio_store::{BlockPatch, Store};
use serde_json::{Map, Value, json};

use super::*;
use crate::calendar::{offset_at, today};
use crate::notebook::now_ms;

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PropRow {
    pub id: String,
    pub name: String,
    /// `text`, `number`, `date`, `select`, `status`, `checkbox`, `url`, `multi_select`.
    pub kind: String,
    pub kind_name: String,
    /// What it says; `None`: nothing.
    pub said: Option<String>,
    /// What there is to write in, of a text, a number or an address.
    pub text: String,
    /// `YYYY-MM-DD`.
    pub day: Option<String>,
    pub on: bool,
    pub options: Vec<String>,
    pub chosen: Vec<String>,
    /// `always`, `hideEmpty` or `hidden`.
    pub seen: String,
    /// It goes under the title.
    pub shown: bool,
}

/// A kind of property, or when it is seen, and its name.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Named {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum PropAct {
    Add { kind: String },
    Rename { id: String, name: String },
    Kind { id: String, kind: String },
    Seen { id: String, seen: String },
    Write { id: String, text: String },
    Day { id: String, day: Option<String> },
    Tick { id: String, on: bool },
    /// The option is put or taken away; one that there was not is made.
    Choose { id: String, option: String },
    Step { id: String, up: bool },
    Delete { id: String },
}

#[uniffi::export]
pub fn prop_kinds() -> Vec<Named> {
    PropType::ALL.into_iter().map(|t| Named { id: t.key().into(), name: t.label().into() }).collect()
}

#[uniffi::export]
pub fn prop_seen() -> Vec<Named> {
    Visibility::ALL.into_iter().map(|v| Named { id: v.key().into(), name: v.label().into() }).collect()
}

pub(crate) fn rows(extra: &Map<String, Value>) -> Vec<PropRow> {
    let (offset, year) = (offset_at(now_ms()), civil_from_days(today()).0);
    let of = |p: Prop| PropRow {
        kind: p.ty.key().into(),
        kind_name: p.ty.label().into(),
        said: p.display(offset, year),
        text: p.edit_text(),
        day: p.day(offset).map(iso_date),
        on: p.checked(),
        chosen: p.values(),
        seen: p.visibility.key().into(),
        shown: p.shown() && !p.is_empty(),
        id: p.id,
        name: p.name,
        options: p.options,
    };
    HeaderMeta::from_extra(extra).props.into_iter().map(of).collect()
}

fn act(props: &mut Vec<Prop>, a: PropAct) -> anyhow::Result<()> {
    let at = |props: &[Prop], id: &str| props.iter().position(|p| p.id == id).context("the property is gone");
    let kind = |k: &str| PropType::from_key(k).context("not a kind of property");
    match a {
        PropAct::Add { kind: k } => {
            let p = new_prop(kind(&k)?, props, Uuid::new_v4().to_string());
            props.push(p);
        }
        PropAct::Rename { id, name } => {
            let i = at(props, &id)?;
            if !name.trim().is_empty() {
                props[i].name = name.trim().into();
            }
        }
        PropAct::Kind { id, kind: k } => {
            let i = at(props, &id)?;
            props[i] = props[i].with_type(kind(&k)?);
        }
        PropAct::Seen { id, seen } => {
            let i = at(props, &id)?;
            props[i].visibility = Visibility::from_key(&seen);
        }
        PropAct::Write { id, text } => {
            let i = at(props, &id)?;
            props[i].value = parse_input(props[i].ty, &text).map_err(|e| Problem::Other { text: e.into() })?;
        }
        PropAct::Day { id, day } => {
            let i = at(props, &id)?;
            props[i].value = day.map_or(Value::Null, |d| {
                let ms = crate::more::day(&d) * 86_400_000;
                json!(ms - offset_at(ms))
            });
        }
        PropAct::Tick { id, on } => {
            let i = at(props, &id)?;
            props[i].value = if on { Value::Bool(true) } else { Value::Null };
        }
        PropAct::Choose { id, option } => {
            let i = at(props, &id)?;
            let (p, o) = (&mut props[i], option.trim());
            if p.ty == PropType::MultiSelect {
                p.toggle_value(o);
            } else if p.value.as_str() == Some(o) {
                p.value = Value::Null;
            } else if !o.is_empty() {
                if !p.options.iter().any(|x| x == o) {
                    p.options.push(o.into());
                }
                p.value = o.into();
            }
        }
        PropAct::Step { id, up } => {
            let i = at(props, &id)?;
            let to = if up { i.checked_sub(1) } else { Some(i + 1).filter(|n| *n < props.len()) };
            if let Some(to) = to {
                props.swap(i, to);
            }
        }
        PropAct::Delete { id } => {
            let i = at(props, &id)?;
            props.remove(i);
        }
    }
    Ok(())
}

fn save(s: &mut Store, page: &str, a: PropAct) -> anyhow::Result<()> {
    let extra = s.page_meta(page)?.context("the page is gone")?.extra;
    let mut h = HeaderMeta::from_extra(&extra);
    act(&mut h.props, a)?;
    s.set_page_field(page, "properties", h.props_json())?;
    if h.legacy_tags {
        // They are now the values of a property.
        s.set_page_field(page, "tags", None)?;
    }
    Ok(())
}

#[uniffi::export]
impl Notebook {
    pub fn prop_act(&self, page: String, act: PropAct) -> Result<()> {
        self.write(|s| save(s, &page, act))
    }

    pub fn describe(&self, page: String, text: String) -> Result<()> {
        let t = text.trim().to_string();
        self.write(|s| s.set_page_field(&page, "description", (!t.is_empty()).then(|| t.into())).map(|_| ()))
    }

    /// How the text of a block is painted. Without anything, as every other.
    pub fn block_look(&self, page: String, block: String, tint: Option<String>, ground: Option<String>, scale: f32) -> Result<()> {
        self.change(&page, Some(&block), |s| {
            let Some(b) = s.load_blocks(&page)?.into_iter().find(|b| b.id == block) else { return Ok(()) };
            let mut extra = b.extra;
            match (Appearance { text: tint, bg: ground, scale }).to_value() {
                Some(v) => extra.insert("appearance".into(), v),
                None => extra.remove("appearance"),
            };
            s.update_block_fields(&page, &block, &BlockPatch { extra: Some(extra), ..Default::default() })?;
            Ok(())
        })
    }
}
