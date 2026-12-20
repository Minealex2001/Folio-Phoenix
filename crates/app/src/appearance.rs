//! Block appearance (`FEATURES.md` section 14): the text colour role, background role and font
//! scale stored in a block's `appearance` object, exactly as the old app writes it
//! (`FolioBlockAppearance.toJson`: only non-default keys, `fontScale` only when not 1.0, the whole
//! object absent when everything is default).
//!
//! Pure logic and token lookups; the page applies it when drawing a text block (`blocks.rs`) and
//! the grip menu changes it (`kinds.rs`). Unknown role names are read tolerantly (the stress vault
//! uses colour names) and are kept as they are until the user picks something else.

use gpui::Hsla;
use serde_json::{Map, Value};

use crate::heights::Shape;
use crate::model::DocBlock;
use crate::theme::Theme;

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

/// Appearance of `b`; default for blocks that are not text.
pub fn of(b: &DocBlock) -> Appearance {
    if b.kind.is_text() { read(&b.extra) } else { Appearance::default() }
}

/// Which role a name stands for. The old app writes the five role names; the colour names
/// are accepted as aliases so data from other sources still shows a colour.
fn canon(role: &str) -> Option<&'static str> {
    Some(match role.trim().to_ascii_lowercase().as_str() {
        "subtle" | "gray" | "grey" => "subtle",
        "primary" | "accent" => "primary",
        "secondary" | "blue" => "secondary",
        "tertiary" | "violet" | "purple" => "tertiary",
        "error" | "red" => "error",
        "green" | "success" => "success",
        "amber" | "yellow" | "orange" | "warning" => "warning",
        "surface" => "surface",
        _ => return None,
    })
}

/// Text colour of a role, `None` for the default / unknown ones.
pub fn text_color(theme: &Theme, role: &str) -> Option<Hsla> {
    Some(match canon(role)? {
        "subtle" => theme.text_muted,
        "primary" => theme.link,
        "secondary" => theme.info,
        "tertiary" => theme.violet,
        "error" => theme.danger_text,
        "success" => theme.success,
        "warning" => theme.warning,
        _ => return None,
    })
}

/// Fill and border of a background role.
pub fn bg_colors(theme: &Theme, role: &str) -> Option<(Hsla, Hsla)> {
    let tint = |c: Hsla, a: f32| Hsla { a, ..c };
    Some(match canon(role)? {
        "surface" | "subtle" => (theme.surface, theme.border),
        "primary" => (theme.accent_soft, tint(theme.accent, 0.38)),
        "secondary" => (theme.info_soft, tint(theme.info, 0.38)),
        "tertiary" => (tint(theme.violet, 0.16), tint(theme.violet, 0.38)),
        "error" => (theme.danger_soft, tint(theme.error, 0.42)),
        "success" => (tint(theme.success, 0.16), tint(theme.success, 0.38)),
        "warning" => (theme.warning_soft, tint(theme.warning, 0.38)),
        _ => return None,
    })
}

/// Extra space a background adds around a block's text: horizontal and vertical padding.
pub const BG_PAD_X: f32 = 10.0;
pub const BG_PAD_Y: f32 = 4.0;

/// The height model's shape of a text row, adjusted for the block's appearance: the font and
/// line grow with the scale, a background takes padding.
pub fn adjust_shape(shape: Shape, ap: &Appearance) -> Shape {
    if ap.is_default() {
        return shape;
    }
    match shape {
        Shape::Text { lead, chrome, font, line } => Shape::Text {
            lead: lead + if ap.bg.is_some() { BG_PAD_X * 2. } else { 0. },
            chrome: chrome + if ap.bg.is_some() { BG_PAD_Y * 2. } else { 0. },
            font: font * ap.scale,
            line: line * ap.scale,
        },
        other => other,
    }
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
        assert_eq!(canon("red"), Some("error"));
        assert_eq!(canon("Primary"), Some("primary"));
        assert_eq!(canon("chartreuse"), None);
    }

    #[test]
    fn scale_grows_text_rows_only() {
        let s = Shape::Text { lead: 0., chrome: 10., font: 15., line: 23. };
        let ap = Appearance::default().with_scale(1.3).with_bg(Some("surface"));
        let Shape::Text { lead, chrome, font, line } = adjust_shape(s, &ap) else { panic!() };
        assert_eq!((lead, chrome), (BG_PAD_X * 2., 10. + BG_PAD_Y * 2.));
        assert!((font - 19.5).abs() < 1e-3 && (line - 29.9).abs() < 1e-3);
        assert_eq!(adjust_shape(Shape::Fixed(5.), &ap), Shape::Fixed(5.));
        assert_eq!(adjust_shape(s, &Appearance::default()), s);
    }
}
