//! Block appearance (`FEATURES.md` section 14): the text colour role, background role and font
//! scale stored in a block's `appearance` object, exactly as the old app writes it
//! (`FolioBlockAppearance.toJson`: only non-default keys, `fontScale` only when not 1.0, the whole
//! object absent when everything is default).
//!
//! Unknown role names are read tolerantly (the stress vault uses colour names) and are kept as they are
//! until the user picks something else. Each application gives the roles their colour.

use folio_core::Ink;
use serde_json::{Map, Value};

/// Smallest and largest scale the old app accepts (`normalized`).
pub const SCALE_MIN: f32 = 0.85;
pub const SCALE_MAX: f32 = 1.45;

/// The size steps of the picker: label and factor.
pub const SCALES: [(&str, f32); 4] = [("S", 0.85), ("M", 1.0), ("L", 1.15), ("XL", 1.3)];

/// Text colour roles of the picker: stored name and label in the current language.
pub fn text_roles() -> [(&'static str, &'static str); 5] {
    [
        ("subtle", folio_i18n::tr_static!("editor-blocks-role-subtle")),
        ("primary", folio_i18n::tr_static!("editor-blocks-role-primary")),
        ("secondary", folio_i18n::tr_static!("editor-blocks-role-secondary")),
        ("tertiary", folio_i18n::tr_static!("editor-blocks-role-tertiary")),
        ("error", folio_i18n::tr_static!("editor-blocks-role-error")),
    ]
}

/// The nine colours of Notion, for the letters and for the background of a block: the stored name
/// (the ids of `folio_core::Ink`) and its label.
pub fn colours() -> [(&'static str, &'static str); 9] {
    Ink::ALL.map(|i| (i.id(), ink_name(i)))
}

/// The name of a colour in the current language.
pub fn ink_name(i: Ink) -> &'static str {
    match i {
        Ink::Gray => folio_i18n::tr_static!("editor-blocks-colour-gray"),
        Ink::Brown => folio_i18n::tr_static!("editor-blocks-colour-brown"),
        Ink::Orange => folio_i18n::tr_static!("editor-blocks-colour-orange"),
        Ink::Yellow => folio_i18n::tr_static!("editor-blocks-colour-yellow"),
        Ink::Green => folio_i18n::tr_static!("editor-blocks-colour-green"),
        Ink::Blue => folio_i18n::tr_static!("editor-blocks-colour-blue"),
        Ink::Purple => folio_i18n::tr_static!("editor-blocks-colour-purple"),
        Ink::Pink => folio_i18n::tr_static!("editor-blocks-colour-pink"),
        Ink::Red => folio_i18n::tr_static!("editor-blocks-colour-red"),
    }
}

/// Background roles of the picker.
pub fn bg_roles() -> [(&'static str, &'static str); 5] {
    [
        ("surface", folio_i18n::tr_static!("editor-blocks-role-neutral")),
        ("primary", folio_i18n::tr_static!("editor-blocks-role-primary")),
        ("secondary", folio_i18n::tr_static!("editor-blocks-role-secondary")),
        ("tertiary", folio_i18n::tr_static!("editor-blocks-role-tertiary")),
        ("error", folio_i18n::tr_static!("editor-blocks-role-error")),
    ]
}

/// What a block's `appearance` object says.
#[derive(Clone, Debug, PartialEq)]
pub struct Appearance {
    pub text: Option<String>,
    pub bg: Option<String>,
    pub scale: f32,
}

impl Default for Appearance {
    fn default() -> Self {
        Self { text: None, bg: None, scale: 1.0 }
    }
}

impl Appearance {
    pub fn is_default(&self) -> bool {
        self.text.is_none() && self.bg.is_none() && (self.scale - 1.0).abs() < 0.001
    }

    /// Same as the old app's `normalized`: trimmed roles, scale clamped, ~1.0 snapped to 1.0.
    fn normalized(mut self) -> Self {
        let clean = |r: Option<String>| r.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        self.text = clean(self.text);
        self.bg = clean(self.bg);
        let s = self.scale.clamp(SCALE_MIN, SCALE_MAX);
        self.scale = if (s - 1.0).abs() < 0.001 { 1.0 } else { s };
        self
    }

    /// The JSON object to store, `None` when all default (the key is then removed).
    pub fn to_value(&self) -> Option<Value> {
        let a = self.clone().normalized();
        if a.is_default() {
            return None;
        }
        let mut m = Map::new();
        if let Some(t) = a.text {
            m.insert("textColorRole".into(), Value::from(t));
        }
        if let Some(b) = a.bg {
            m.insert("backgroundRole".into(), Value::from(b));
        }
        if (a.scale - 1.0).abs() >= 0.001 {
            m.insert("fontScale".into(), Value::from(round2(a.scale)));
        }
        Some(Value::Object(m))
    }

    pub fn with_text(mut self, role: Option<&str>) -> Self {
        self.text = role.map(str::to_string);
        self
    }

    pub fn with_bg(mut self, role: Option<&str>) -> Self {
        self.bg = role.map(str::to_string);
        self
    }

    pub fn with_scale(mut self, scale: f32) -> Self {
        self.scale = scale;
        self
    }
}

fn round2(v: f32) -> f64 {
    ((v as f64) * 100.0).round() / 100.0
}

/// Read the `appearance` field of a block's extras (tolerant: anything odd means default).
pub fn read(extra: &Map<String, Value>) -> Appearance {
    let Some(Value::Object(o)) = extra.get("appearance") else { return Appearance::default() };
    let role = |k: &str| o.get(k).and_then(Value::as_str).map(str::to_string);
    Appearance { text: role("textColorRole"), bg: role("backgroundRole"), scale: o.get("fontScale").and_then(Value::as_f64).unwrap_or(1.0) as f32 }
        .normalized()
}

/// Which role a name stands for. The old app writes the five role names; the nine colours of
/// [`colours`] are themselves, and other names are accepted as aliases.
pub fn canon(role: &str) -> Option<&'static str> {
    if let Some(i) = Ink::from_name(role) {
        return Some(i.id());
    }
    Some(match role.trim().to_ascii_lowercase().as_str() {
        "subtle" => "subtle",
        "primary" | "accent" => "primary",
        "secondary" => "secondary",
        "tertiary" | "violet" => "tertiary",
        "error" => "error",
        "success" => "success",
        "amber" | "warning" => "warning",
        "surface" => "surface",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn extra(v: Value) -> Map<String, Value> {
        let mut m = Map::new();
        m.insert("appearance".into(), v);
        m
    }

    #[test]
    fn reads_what_the_old_app_writes() {
        let a = read(&extra(json!({"textColorRole":"primary","backgroundRole":"surface","fontScale":1.15})));
        assert_eq!(a, Appearance { text: Some("primary".into()), bg: Some("surface".into()), scale: 1.15 });
        assert_eq!(read(&Map::new()), Appearance::default());
        assert_eq!(read(&extra(json!("nonsense"))), Appearance::default());
        // clamped like `normalized`
        assert_eq!(read(&extra(json!({"fontScale": 3.0}))).scale, SCALE_MAX);
        assert_eq!(read(&extra(json!({"fontScale": 0.2}))).scale, SCALE_MIN);
        assert_eq!(read(&extra(json!({"fontScale": 1.0004}))).scale, 1.0);
        assert_eq!(read(&extra(json!({"textColorRole": "  "}))).text, None);
    }

    #[test]
    fn writes_only_non_default_keys() {
        assert_eq!(Appearance::default().to_value(), None);
        assert_eq!(Appearance::default().with_scale(1.3).to_value(), Some(json!({"fontScale": 1.3})));
        assert_eq!(
            Appearance::default().with_text(Some("error")).with_bg(Some("primary")).to_value(),
            Some(json!({"textColorRole":"error","backgroundRole":"primary"}))
        );
        // Back to all default: the whole object goes away.
        let a = Appearance::default().with_text(Some("error")).with_text(None);
        assert_eq!(a.to_value(), None);
        // The serialized text matches what Dart's jsonEncode gives.
        let v = Appearance::default().with_scale(0.85).to_value().unwrap();
        assert_eq!(serde_json::to_string(&v).unwrap(), r#"{"fontScale":0.85}"#);
    }

    #[test]
    fn aliases_and_unknown_roles() {
        assert_eq!(canon("error"), Some("error"));
        for (id, _) in colours() {
            assert_eq!(canon(id), Some(id));
        }
        assert_eq!(canon("Grey"), Some("gray"));
        assert_eq!(canon("Primary"), Some("primary"));
        assert_eq!(canon("chartreuse"), None);
    }
}
