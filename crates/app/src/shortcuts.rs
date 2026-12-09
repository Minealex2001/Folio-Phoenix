//! Markdown shortcuts typed at the start of a block (`# `, `- `, `1. `, ...).

use crate::model::Kind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    Heading(u8),
    Bullet,
    Numbered,
    Todo { checked: bool },
    Quote,
}

impl Shortcut {
    pub fn kind(self) -> Kind {
        match self {
            Shortcut::Heading(1) => Kind::H1,
            Shortcut::Heading(2) => Kind::H2,
            Shortcut::Heading(_) => Kind::H3,
            Shortcut::Bullet => Kind::Bullet,
            Shortcut::Numbered => Kind::Numbered(1),
            Shortcut::Todo { .. } => Kind::Todo,
            Shortcut::Quote => Kind::Quote,
        }
    }

    pub fn checked(self) -> bool {
        matches!(self, Shortcut::Todo { checked: true })
    }
}

/// `prefix` is everything before the typed space (the whole text before the
/// cursor). Returns the shortcut it spells, if any.
pub fn detect(prefix: &str) -> Option<Shortcut> {
    Some(match prefix {
        "#" => Shortcut::Heading(1),
        "##" => Shortcut::Heading(2),
        "###" => Shortcut::Heading(3),
        "-" | "*" => Shortcut::Bullet,
        "[]" | "[ ]" => Shortcut::Todo { checked: false },
        "[x]" | "[X]" => Shortcut::Todo { checked: true },
        ">" => Shortcut::Quote,
        p if p.len() >= 2
            && p.len() <= 9
            && p.ends_with('.')
            && p[..p.len() - 1].bytes().all(|b| b.is_ascii_digit()) =>
        {
            Shortcut::Numbered
        }
        _ => return None,
    })
}

/// Whether typing a space after `prefix` in a block of `kind` converts it.
/// Code-like and non-text blocks never convert, nor does a block that already
/// has the target kind (the characters then stay literal).
pub fn applies(kind: &Kind, shortcut: Shortcut) -> bool {
    kind.is_text() && !kind.same_family(&shortcut.kind())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_all_shortcuts() {
        assert_eq!(detect("#"), Some(Shortcut::Heading(1)));
        assert_eq!(detect("##"), Some(Shortcut::Heading(2)));
        assert_eq!(detect("###"), Some(Shortcut::Heading(3)));
        assert_eq!(detect("-"), Some(Shortcut::Bullet));
        assert_eq!(detect("*"), Some(Shortcut::Bullet));
        assert_eq!(detect("1."), Some(Shortcut::Numbered));
        assert_eq!(detect("12."), Some(Shortcut::Numbered));
        assert_eq!(detect("[]"), Some(Shortcut::Todo { checked: false }));
        assert_eq!(detect("[ ]"), Some(Shortcut::Todo { checked: false }));
        assert_eq!(detect("[x]"), Some(Shortcut::Todo { checked: true }));
        assert_eq!(detect(">"), Some(Shortcut::Quote));
    }

    #[test]
    fn rejects_everything_else() {
        for p in ["", "####", "--", "a.", ".", "1", "1a.", "x #", " #", "# ", "[", "[]x", "١."] {
            assert_eq!(detect(p), None, "{p:?}");
        }
    }

    #[test]
    fn applies_rules() {
        assert!(applies(&Kind::Paragraph, Shortcut::Bullet));
        assert!(applies(&Kind::Bullet, Shortcut::Todo { checked: false }));
        assert!(applies(&Kind::H1, Shortcut::Heading(2)));
        assert!(!applies(&Kind::H1, Shortcut::Heading(1)));
        assert!(!applies(&Kind::Bullet, Shortcut::Bullet));
        assert!(!applies(&Kind::Code { language: None }, Shortcut::Bullet));
        assert!(!applies(&Kind::Divider, Shortcut::Quote));
    }

    #[test]
    fn kinds() {
        assert_eq!(Shortcut::Heading(2).kind(), Kind::H2);
        assert!(Shortcut::Todo { checked: true }.checked());
    }
}
