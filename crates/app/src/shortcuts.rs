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

/// Where the line the caret is on starts, and the shortcut typed there: `- ` on a new line of a paragraph
/// (Shift+Enter) starts a block of its own. `prefix` is the text before the typed space.
pub fn detect_line(prefix: &str) -> Option<(usize, Shortcut)> {
    let start = prefix.rfind('\n')? + 1;
    Some((start, detect(&prefix[start..])?))
}

/// The language of a code fence that is all the text there is: ```` ``` ````, ```` ```rust ```` or the same with `~~~`.
/// `None`: not a fence, or one that `formula_view` turns into something else. A name Folio has no colours for gives
/// plain text.
pub fn fence(text: &str) -> Option<&'static str> {
    let t = text.trim_end();
    let word = t.strip_prefix("```").or_else(|| t.strip_prefix("~~~"))?;
    if word.chars().any(|c| c.is_whitespace() || c == '`' || c == '~') || matches!(word, "mermaid" | "math") {
        return None;
    }
    let w = word.to_ascii_lowercase();
    let id = match w.as_str() {
        "" | "text" | "txt" => "plaintext",
        "js" | "jsx" => "javascript",
        "ts" | "tsx" => "typescript",
        "py" => "python",
        "rs" => "rust",
        "sh" | "shell" | "zsh" => "bash",
        "yml" => "yaml",
        "kt" => "kotlin",
        "c" | "c++" => "cpp",
        "html" => "xml",
        "c#" | "cs" => "csharp",
        "md" => "markdown",
        "rb" => "ruby",
        "golang" => "go",
        w => w,
    };
    Some(crate::code::LANGUAGES.iter().find(|(l, _)| *l == id).map_or("plaintext", |(l, _)| l))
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
    fn a_marker_on_a_new_line_is_found_with_its_place() {
        assert_eq!(detect_line("uno\n-"), Some((4, Shortcut::Bullet)));
        assert_eq!(detect_line("ñ\ndos\n1."), Some((7, Shortcut::Numbered)));
        assert_eq!(detect_line("-"), None, "the start of the block is `detect`'s");
        assert_eq!(detect_line("uno\ndos -"), None);
    }

    #[test]
    fn fences_name_a_language() {
        assert_eq!(fence("```"), Some("plaintext"));
        assert_eq!(fence("```rust "), Some("rust"));
        assert_eq!(fence("~~~JS"), Some("javascript"));
        assert_eq!(fence("```py"), Some("python"));
        assert_eq!(fence("```nosé"), Some("plaintext"));
        for t in ["``", "```mermaid", "```math", "```rust\nfn", "a ```", "````", "```let x"] {
            assert_eq!(fence(t), None, "{t:?}");
        }
        // Every short name leads to a language there is.
        for w in ["js", "ts", "py", "rs", "sh", "yml", "kt", "c++", "cs", "md", "rb", "golang"] {
            assert_ne!(fence(&format!("```{w}")), Some("plaintext"), "{w}");
        }
    }

    #[test]
    fn kinds() {
        assert_eq!(Shortcut::Heading(2).kind(), Kind::H2);
        assert!(Shortcut::Todo { checked: true }.checked());
    }
}
