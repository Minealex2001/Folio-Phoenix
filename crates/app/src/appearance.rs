//! Block appearance on the desktop: what it is and how it is kept lives in `folio_interop::look`; here, the
//! colours of the theme and the height of a row. The page applies it when drawing a text block (`blocks.rs`)
//! and the grip menu changes it (`kinds.rs`).

use folio_core::Ink;
use gpui::Hsla;

use crate::heights::Shape;
use crate::model::DocBlock;
use crate::theme::Theme;

pub use folio_interop::look::{Appearance, SCALES, bg_roles, canon, colours, read, text_roles};

/// Appearance of `b`; default for blocks that are not text.
pub fn of(b: &DocBlock) -> Appearance {
    if b.kind.is_text() { read(&b.extra) } else { Appearance::default() }
}

/// Text colour of a role, `None` for the default / unknown ones.
pub fn text_color(theme: &Theme, role: &str) -> Option<Hsla> {
    let role = canon(role)?;
    if let Some(i) = Ink::from_name(role) {
        return Some(crate::theme::ink(&theme.inks, i));
    }
    Some(match role {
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
    let role = canon(role)?;
    if let Some(i) = Ink::from_name(role) {
        let fill = crate::theme::mark(&theme.grounds, folio_core::Highlight::from_name(role));
        return Some((fill, tint(crate::theme::ink(&theme.inks, i), 0.34)));
    }
    Some(match role {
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

/// What it adds around the block: a callout has a ground of its own, that takes the colour.
pub fn around(b: &crate::model::DocBlock) -> Appearance {
    let ap = of(b);
    if matches!(b.kind, crate::model::Kind::Callout { .. }) { ap.with_bg(None) } else { ap }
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
