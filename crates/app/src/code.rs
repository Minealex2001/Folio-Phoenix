//! Code blocks: the language list of the old app, a small dependency-free
//! syntax highlighter, and the indentation helpers of the in-place editor.
//!
//! Pure logic, no GPUI types.
//!
//! # Encoding (same as the Flutter app)
//!
//! A `code` block keeps its source verbatim in `text` (newlines included, no
//! inline Markdown), the language id in `codeLanguage` (absent = `dart`, the
//! old app's default) and an optional `codeWrap: true` when the user turned
//! soft wrapping on (absent = off).
//!
//! # Highlighting
//!
//! No new dependency: a hand-written lexer that knows comments, strings,
//! numbers, keywords, literals and capitalised type names for the 32 languages
//! of the language picker. It is a lexer, not a parser: good enough to make
//! code readable, never to be exact. Blocks over [`MAX_HIGHLIGHT_BYTES`] stay
//! plain so typing in a huge paste never slows down.

use std::ops::Range;

/// Height of the header strip (language, wrap, copy) of a code block, in px.
pub const HEADER_H: f32 = 30.;

/// Spaces one Tab press indents by.
pub const INDENT: &str = "    ";
/// Largest block that is highlighted.
pub const MAX_HIGHLIGHT_BYTES: usize = 200_000;
/// Language shown (and highlighted) when the block names none: the old app's default.
pub const DEFAULT_LANGUAGE: &str = "dart";

/// Id and Spanish label of every language the picker offers (the old app's 32).
pub const LANGUAGES: &[(&str, &str)] = &[
    ("dart", "Dart"),
    ("typescript", "TypeScript"),
    ("javascript", "JavaScript"),
    ("python", "Python"),
    ("json", "JSON"),
    ("yaml", "YAML"),
    ("markdown", "Markdown"),
    ("diff", "Diff"),
    ("sql", "SQL"),
    ("bash", "Bash / Shell"),
    ("cpp", "C / C++"),
    ("java", "Java"),
    ("kotlin", "Kotlin"),
    ("rust", "Rust"),
    ("go", "Go"),
    ("xml", "HTML / XML"),
    ("css", "CSS"),
    ("csharp", "C#"),
    ("php", "PHP"),
    ("ruby", "Ruby"),
    ("swift", "Swift"),
    ("r", "R"),
    ("scala", "Scala"),
    ("perl", "Perl"),
    ("objectivec", "Objective-C"),
    ("powershell", "PowerShell"),
    ("dockerfile", "Dockerfile"),
    ("toml", "TOML"),
    ("ini", "INI"),
    ("graphql", "GraphQL"),
    ("protobuf", "Protobuf"),
    ("plaintext", "Texto plano"),
];

/// The id to use for a stored value: the stored id (an unknown one, like an Obsidian `dataview` fence, is kept: it
/// shows under its own name, without colours), else the default.
pub fn effective_language(stored: Option<&str>) -> &str {
    stored.map(str::trim).filter(|s| !s.is_empty()).unwrap_or(DEFAULT_LANGUAGE)
}

/// Label of a language id (unknown ids show as themselves).
pub fn language_label(id: &str) -> &str {
    if id == "plaintext" {
        return folio_i18n::tr_static!("editor-blocks-lang-plaintext");
    }
    LANGUAGES.iter().find(|(i, _)| *i == id).map_or(id, |(_, l)| l)
}

/// What a highlighted run is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tok {
    Keyword,
    String,
    Number,
    Comment,
    /// `true`, `false`, `null`, ...
    Literal,
    /// Capitalised identifier (a type or class name).
    Type,
    /// A removed line of a diff.
    Removed,
}

/// A highlighted byte range of the source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub range: Range<usize>,
    pub tok: Tok,
}

struct Syntax {
    line_comments: &'static [&'static str],
    block_comment: Option<(&'static str, &'static str)>,
    /// Quote characters that open a string.
    quotes: &'static [u8],
    /// `"""` / `'''` strings (Python).
    triple: bool,
    keywords: &'static [&'static str],
    literals: &'static [&'static str],
    /// Capitalised words are types.
    types: bool,
    /// Keywords match in any case (SQL).
    nocase: bool,
}

const C_LIKE: &[&str] = &["//"];
const C_BLOCK: Option<(&str, &str)> = Some(("/*", "*/"));
const HASH: &[&str] = &["#"];

const JS_KW: &[&str] = &[
    "abstract", "as", "async", "await", "break", "case", "catch", "class", "const", "continue", "debugger", "declare", "default",
    "delete", "do", "else", "enum", "export", "extends", "finally", "for", "from", "function", "get", "if", "implements", "import",
    "in", "instanceof", "interface", "is", "keyof", "let", "namespace", "new", "of", "private", "protected", "public", "readonly",
    "return", "set", "static", "super", "switch", "this", "throw", "try", "type", "typeof", "var", "void", "while", "with", "yield",
];
const DART_KW: &[&str] = &[
    "abstract", "as", "assert", "async", "await", "break", "case", "catch", "class", "const", "continue", "covariant", "default",
    "deferred", "do", "dynamic", "else", "enum", "export", "extends", "extension", "external", "factory", "final", "finally", "for",
    "get", "hide", "if", "implements", "import", "in", "interface", "is", "late", "library", "mixin", "new", "on", "operator", "part",
    "required", "rethrow", "return", "sealed", "set", "show", "static", "super", "switch", "sync", "this", "throw", "try", "typedef",
    "var", "void", "while", "with", "yield", "int", "double", "num", "bool",
];
const JAVA_KW: &[&str] = &[
    "abstract", "assert", "boolean", "break", "byte", "case", "catch", "char", "class", "const", "continue", "default", "do",
    "double", "else", "enum", "extends", "final", "finally", "float", "for", "if", "implements", "import", "instanceof", "int",
    "interface", "long", "native", "new", "package", "private", "protected", "public", "return", "short", "static", "super",
    "switch", "synchronized", "this", "throw", "throws", "try", "var", "void", "volatile", "while", "record", "sealed",
];
const KOTLIN_KW: &[&str] = &[
    "abstract", "as", "break", "by", "catch", "class", "companion", "const", "continue", "data", "do", "else", "enum", "final",
    "finally", "for", "fun", "if", "import", "in", "init", "inline", "interface", "internal", "is", "lateinit", "object", "open",
    "override", "package", "private", "protected", "public", "return", "sealed", "super", "suspend", "this", "throw", "try",
    "typealias", "val", "var", "when", "where", "while",
];
const CSHARP_KW: &[&str] = &[
    "abstract", "as", "async", "await", "base", "bool", "break", "byte", "case", "catch", "char", "class", "const", "continue",
    "decimal", "default", "do", "double", "else", "enum", "event", "explicit", "extern", "finally", "fixed", "float", "for",
    "foreach", "if", "implicit", "in", "int", "interface", "internal", "is", "lock", "long", "namespace", "new", "object",
    "operator", "out", "override", "params", "private", "protected", "public", "readonly", "ref", "return", "sealed", "short",
    "static", "string", "struct", "switch", "this", "throw", "try", "typeof", "uint", "ulong", "using", "var", "virtual", "void",
    "volatile", "while", "yield",
];
const SCALA_KW: &[&str] = &[
    "abstract", "case", "catch", "class", "def", "do", "else", "extends", "final", "finally", "for", "forSome", "given", "if",
    "implicit", "import", "lazy", "match", "new", "object", "override", "package", "private", "protected", "return", "sealed",
    "super", "this", "throw", "trait", "try", "type", "val", "var", "while", "with", "yield",
];
const CPP_KW: &[&str] = &[
    "alignas", "auto", "bool", "break", "case", "catch", "char", "class", "const", "constexpr", "continue", "default", "delete",
    "do", "double", "else", "enum", "explicit", "extern", "float", "for", "friend", "goto", "if", "inline", "int", "long",
    "mutable", "namespace", "new", "noexcept", "operator", "private", "protected", "public", "register", "return", "short",
    "signed", "sizeof", "static", "struct", "switch", "template", "this", "throw", "try", "typedef", "typename", "union",
    "unsigned", "using", "virtual", "void", "volatile", "while", "include", "define", "ifdef", "ifndef", "endif", "interface",
    "implementation", "end", "property", "synthesize", "self", "super",
];
const RUST_KW: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "fn", "for", "if", "impl",
    "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "static", "struct", "super", "trait",
    "type", "unsafe", "use", "where", "while", "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128",
    "usize", "f32", "f64", "bool", "char", "str",
];
const GO_KW: &[&str] = &[
    "break", "case", "chan", "const", "continue", "default", "defer", "else", "fallthrough", "for", "func", "go", "goto", "if",
    "import", "interface", "map", "package", "range", "return", "select", "struct", "switch", "type", "var", "int", "int64",
    "uint", "string", "bool", "byte", "rune", "float64", "error",
];
const SWIFT_KW: &[&str] = &[
    "actor", "as", "associatedtype", "async", "await", "break", "case", "catch", "class", "continue", "default", "defer", "deinit",
    "do", "else", "enum", "extension", "fallthrough", "fileprivate", "for", "func", "guard", "if", "import", "in", "init",
    "inout", "internal", "is", "let", "open", "operator", "private", "protocol", "public", "return", "self", "static", "struct",
    "subscript", "super", "switch", "throw", "throws", "try", "typealias", "var", "where", "while",
];
const PHP_KW: &[&str] = &[
    "abstract", "and", "array", "as", "break", "case", "catch", "class", "clone", "const", "continue", "declare", "default", "do",
    "echo", "else", "elseif", "empty", "extends", "final", "finally", "fn", "for", "foreach", "function", "global", "if",
    "implements", "include", "instanceof", "interface", "isset", "namespace", "new", "or", "private", "protected", "public",
    "require", "return", "static", "switch", "throw", "trait", "try", "use", "var", "while", "yield",
];
const PY_KW: &[&str] = &[
    "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except", "finally",
    "for", "from", "global", "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try",
    "while", "with", "yield", "match", "case", "self",
];
const RUBY_KW: &[&str] = &[
    "alias", "and", "begin", "break", "case", "class", "def", "defined?", "do", "else", "elsif", "end", "ensure", "for", "if",
    "in", "module", "next", "not", "or", "redo", "rescue", "retry", "return", "self", "super", "then", "undef", "unless",
    "until", "when", "while", "yield", "require", "attr_accessor", "puts",
];
const SH_KW: &[&str] = &[
    "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac", "in", "function", "select", "return",
    "exit", "export", "local", "readonly", "echo", "cd", "source", "alias", "unset", "set", "shift", "trap", "eval", "exec",
];
const PS_KW: &[&str] = &[
    "begin", "break", "catch", "class", "continue", "data", "do", "dynamicparam", "else", "elseif", "end", "exit", "filter",
    "finally", "for", "foreach", "function", "if", "in", "param", "process", "return", "switch", "throw", "trap", "try", "until",
    "using", "while", "write-host", "get-childitem", "set-location", "import-module",
];
const SQL_KW: &[&str] = &[
    "add", "all", "alter", "and", "as", "asc", "between", "by", "case", "check", "column", "constraint", "create", "cross",
    "database", "default", "delete", "desc", "distinct", "drop", "else", "end", "exists", "foreign", "from", "full", "group",
    "having", "if", "in", "index", "inner", "insert", "into", "is", "join", "key", "left", "like", "limit", "not", "offset", "on",
    "or", "order", "outer", "primary", "references", "right", "select", "set", "table", "then", "union", "unique", "update",
    "values", "view", "when", "where", "with", "int", "integer", "text", "varchar", "boolean", "date", "timestamp", "begin",
    "commit", "rollback", "transaction", "returning",
];
const R_KW: &[&str] = &["if", "else", "repeat", "while", "function", "for", "next", "break", "in", "library", "return"];
const PERL_KW: &[&str] = &[
    "my", "our", "local", "sub", "if", "elsif", "else", "unless", "while", "until", "for", "foreach", "return", "last", "next",
    "use", "no", "package", "require", "print", "die", "eval", "and", "or", "not", "qw",
];
const DOCKER_KW: &[&str] = &[
    "FROM", "RUN", "CMD", "LABEL", "EXPOSE", "ENV", "ADD", "COPY", "ENTRYPOINT", "VOLUME", "USER", "WORKDIR", "ARG", "ONBUILD",
    "STOPSIGNAL", "HEALTHCHECK", "SHELL", "AS",
];
const GQL_KW: &[&str] = &[
    "query", "mutation", "subscription", "fragment", "on", "type", "interface", "union", "enum", "input", "scalar", "schema",
    "extend", "implements", "directive",
];
const PROTO_KW: &[&str] = &[
    "syntax", "package", "import", "option", "message", "enum", "service", "rpc", "returns", "oneof", "map", "repeated", "optional",
    "required", "reserved", "extensions", "stream", "string", "bytes", "bool", "int32", "int64", "uint32", "uint64", "double",
    "float", "sint32", "sint64", "fixed32", "fixed64",
];
const CSS_KW: &[&str] = &["important", "media", "import", "keyframes", "font-face", "supports"];

const LIT_COMMON: &[&str] = &["true", "false", "null", "nil", "None", "True", "False", "undefined", "NaN", "Infinity"];
const LIT_SQL: &[&str] = &["true", "false", "null"];

fn syntax_for(lang: &str) -> Option<Syntax> {
    let c = |kw, lit, types, quotes: &'static [u8]| Syntax {
        line_comments: C_LIKE,
        block_comment: C_BLOCK,
        quotes,
        triple: false,
        keywords: kw,
        literals: lit,
        types,
        nocase: false,
    };
    let hash = |kw, lit, types, triple| Syntax {
        line_comments: HASH,
        block_comment: None,
        quotes: b"\"'",
        triple,
        keywords: kw,
        literals: lit,
        types,
        nocase: false,
    };
    Some(match lang {
        "dart" => c(DART_KW, LIT_COMMON, true, b"\"'"),
        "typescript" | "javascript" => c(JS_KW, LIT_COMMON, true, b"\"'`"),
        "java" => c(JAVA_KW, LIT_COMMON, true, b"\"'"),
        "kotlin" => c(KOTLIN_KW, LIT_COMMON, true, b"\"'"),
        "csharp" => c(CSHARP_KW, LIT_COMMON, true, b"\"'"),
        "scala" => c(SCALA_KW, LIT_COMMON, true, b"\"'"),
        "cpp" | "objectivec" => c(CPP_KW, &["true", "false", "NULL", "nullptr", "YES", "NO", "nil"], true, b"\"'"),
        "rust" => c(RUST_KW, &["true", "false", "None", "Some", "Ok", "Err"], true, b"\"'"),
        "go" => c(GO_KW, &["true", "false", "nil", "iota"], false, b"\"'`"),
        "swift" => c(SWIFT_KW, LIT_COMMON, true, b"\""),
        "php" => Syntax { line_comments: &["//", "#"], ..c(PHP_KW, LIT_COMMON, true, b"\"'") },
        "protobuf" => c(PROTO_KW, LIT_COMMON, true, b"\"'"),
        "graphql" => Syntax { line_comments: HASH, block_comment: None, ..c(GQL_KW, LIT_COMMON, true, b"\"") },
        "json" => Syntax { line_comments: &[], block_comment: None, ..c(&[], &["true", "false", "null"], false, b"\"") },
        "css" => Syntax { line_comments: &[], ..c(CSS_KW, &[], false, b"\"'") },
        "python" => hash(PY_KW, LIT_COMMON, true, true),
        "ruby" => hash(RUBY_KW, LIT_COMMON, true, false),
        "bash" => hash(SH_KW, &["true", "false"], false, false),
        "powershell" => Syntax { nocase: true, block_comment: Some(("<#", "#>")), ..hash(PS_KW, &["true", "false", "null"], false, false) },
        "perl" => hash(PERL_KW, &["undef"], false, false),
        "r" => hash(R_KW, &["TRUE", "FALSE", "NULL", "NA", "Inf", "NaN"], false, false),
        "yaml" => hash(&[], &["true", "false", "null", "yes", "no", "True", "False", "Null", "~"], false, false),
        "toml" => hash(&[], &["true", "false"], false, false),
        "ini" => Syntax { line_comments: &[";", "#"], ..hash(&[], &["true", "false", "yes", "no", "on", "off"], false, false) },
        "dockerfile" => hash(DOCKER_KW, &[], false, false),
        "sql" => Syntax {
            line_comments: &["--"],
            block_comment: C_BLOCK,
            quotes: b"'\"`",
            triple: false,
            keywords: SQL_KW,
            literals: LIT_SQL,
            types: false,
            nocase: true,
        },
        _ => return None,
    })
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b'$' || b >= 0x80
}

fn is_ident(b: u8) -> bool {
    is_ident_start(b) || b.is_ascii_digit()
}

fn starts_with_at(b: &[u8], i: usize, pat: &str) -> bool {
    b.get(i..).is_some_and(|s| s.starts_with(pat.as_bytes()))
}

/// End of the line that holds `i` (the index of its `\n`, or the text length).
fn eol(b: &[u8], i: usize) -> usize {
    b[i..].iter().position(|&c| c == b'\n').map_or(b.len(), |p| i + p)
}

/// Highlighted runs of `text` written in language `lang` (a picker id), sorted and
/// non-overlapping. Unknown languages, plain text and Markdown give none.
pub fn highlight(lang: &str, text: &str) -> Vec<Token> {
    if text.len() > MAX_HIGHLIGHT_BYTES || text.is_empty() {
        return Vec::new();
    }
    match lang {
        "diff" => return diff_tokens(text),
        "xml" => return markup_tokens(text),
        _ => {}
    }
    let Some(syn) = syntax_for(lang) else { return Vec::new() };
    lex(&syn, text)
}

fn lex(syn: &Syntax, text: &str) -> Vec<Token> {
    let b = text.as_bytes();
    let n = b.len();
    let mut out: Vec<Token> = Vec::new();
    let mut i = 0;
    while i < n {
        let c = b[i];
        if let Some((open, close)) = syn.block_comment
            && starts_with_at(b, i, open)
        {
            let from = i + open.len();
            let end = text[from..].find(close).map_or(n, |p| from + p + close.len());
            out.push(Token { range: i..end, tok: Tok::Comment });
            i = end;
            continue;
        }
        if syn.line_comments.iter().any(|lc| starts_with_at(b, i, lc)) {
            let end = eol(b, i);
            out.push(Token { range: i..end, tok: Tok::Comment });
            i = end;
            continue;
        }
        if syn.quotes.contains(&c) {
            let end = string_end(b, i, syn);
            out.push(Token { range: i..end, tok: Tok::String });
            i = end;
            continue;
        }
        if c.is_ascii_digit() {
            let mut j = i + 1;
            while j < n && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || (b[j] == b'.' && b.get(j + 1).is_some_and(u8::is_ascii_digit))) {
                j += 1;
            }
            out.push(Token { range: i..j, tok: Tok::Number });
            i = j;
            continue;
        }
        if is_ident_start(c) {
            let mut j = i + 1;
            while j < n && is_ident(b[j]) {
                j += 1;
            }
            // Ruby's `defined?`, shell flags etc. are not worth special cases.
            let word = &text[i..j];
            let hit = |list: &[&str]| {
                if syn.nocase { list.iter().any(|k| k.eq_ignore_ascii_case(word)) } else { list.contains(&word) }
            };
            let tok = if hit(syn.literals) {
                Some(Tok::Literal)
            } else if hit(syn.keywords) {
                Some(Tok::Keyword)
            } else if syn.types && word.as_bytes()[0].is_ascii_uppercase() && word.len() > 1 {
                Some(Tok::Type)
            } else {
                None
            };
            if let Some(tok) = tok {
                out.push(Token { range: i..j, tok });
            }
            i = j;
            continue;
        }
        i += 1;
    }
    out
}

/// End (exclusive) of the string that opens at `i`.
fn string_end(b: &[u8], i: usize, syn: &Syntax) -> usize {
    let q = b[i];
    let n = b.len();
    if syn.triple && b.get(i + 1) == Some(&q) && b.get(i + 2) == Some(&q) {
        let mut j = i + 3;
        while j < n {
            if b[j] == b'\\' {
                j += 2;
                continue;
            }
            if b[j] == q && b.get(j + 1) == Some(&q) && b.get(j + 2) == Some(&q) {
                return j + 3;
            }
            j += 1;
        }
        return n;
    }
    let multiline = q == b'`';
    let mut j = i + 1;
    while j < n {
        match b[j] {
            b'\\' => j += 2,
            c if c == q => return j + 1,
            b'\n' if !multiline => return j,
            _ => j += 1,
        }
    }
    n
}

fn diff_tokens(text: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches('\n');
        let tok = if body.starts_with("+++") || body.starts_with("---") || body.starts_with("diff ") || body.starts_with("index ") {
            Some(Tok::Keyword)
        } else if body.starts_with("@@") {
            Some(Tok::Number)
        } else if body.starts_with('+') {
            Some(Tok::String)
        } else if body.starts_with('-') {
            Some(Tok::Removed)
        } else {
            None
        };
        if let Some(tok) = tok
            && !body.is_empty()
        {
            out.push(Token { range: start..start + body.len(), tok });
        }
        start += line.len();
    }
    out
}

fn markup_tokens(text: &str) -> Vec<Token> {
    let b = text.as_bytes();
    let n = b.len();
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        if starts_with_at(b, i, "<!--") {
            let end = text[i + 4..].find("-->").map_or(n, |p| i + 4 + p + 3);
            out.push(Token { range: i..end, tok: Tok::Comment });
            i = end;
        } else if b[i] == b'<' && b.get(i + 1).is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, b'/' | b'!' | b'?')) {
            // The tag name is a keyword, attribute values are strings.
            let mut j = i + 1;
            if b[j] == b'/' || b[j] == b'!' || b[j] == b'?' {
                j += 1;
            }
            let name_start = j;
            while j < n && (b[j].is_ascii_alphanumeric() || matches!(b[j], b'-' | b'_' | b':')) {
                j += 1;
            }
            out.push(Token { range: i..name_start.max(i + 1), tok: Tok::Keyword });
            if name_start < j {
                out.push(Token { range: name_start..j, tok: Tok::Keyword });
            }
            while j < n && b[j] != b'>' {
                if b[j] == b'"' || b[j] == b'\'' {
                    let q = b[j];
                    let end = b[j + 1..].iter().position(|&c| c == q).map_or(n, |p| j + 2 + p);
                    out.push(Token { range: j..end, tok: Tok::String });
                    j = end;
                } else {
                    j += 1;
                }
            }
            if j < n {
                out.push(Token { range: j..j + 1, tok: Tok::Keyword });
                j += 1;
            }
            i = j;
        } else {
            i += 1;
        }
    }
    // Merge the adjacent keyword pieces and keep the order.
    out.sort_by_key(|t| t.range.start);
    let mut merged: Vec<Token> = Vec::with_capacity(out.len());
    for t in out {
        match merged.last_mut() {
            Some(last) if last.tok == t.tok && last.range.end == t.range.start => last.range.end = t.range.end,
            _ => merged.push(t),
        }
    }
    merged
}

// ---------------------------------------------------------------- editing helpers

/// Start of the line that holds `at`.
fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |p| p + 1)
}

/// What Enter inserts at `caret` (`sel` is replaced): a newline plus the indentation of
/// the current line, one level deeper after an opening bracket.
pub fn newline_with_indent(text: &str, caret: usize) -> String {
    let caret = caret.min(text.len());
    let ls = line_start(text, caret);
    let line_before = &text[ls..caret];
    let lead: String = line_before.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
    let opens = line_before.trim_end().ends_with(['{', '(', '[']);
    format!("\n{lead}{}", if opens { INDENT } else { "" })
}

/// Result of Tab / Shift+Tab: the whole new text and the new selection.
pub type Indented = (String, Range<usize>);

/// Tab (`outdent = false`) or Shift+Tab on selection `sel`.
///
/// * Tab with a caret, or a selection inside one line, inserts spaces up to the next
///   multiple of four columns (the selection is replaced).
/// * A selection over several lines indents every non-empty line it touches.
/// * Shift+Tab removes up to four leading spaces (or one tab) from every line it touches.
///
/// Returns `None` when nothing changes (outdenting unindented lines).
pub fn indent_selection(text: &str, sel: Range<usize>, outdent: bool) -> Option<Indented> {
    let (s, e) = (sel.start.min(sel.end).min(text.len()), sel.start.max(sel.end).min(text.len()));
    let multi = text[s..e].contains('\n');
    if !outdent && !multi {
        let ls = line_start(text, s);
        let col = text[ls..s].chars().count();
        let pad = INDENT.len() - col % INDENT.len();
        let mut out = String::with_capacity(text.len() + pad);
        out.push_str(&text[..s]);
        out.push_str(&" ".repeat(pad));
        out.push_str(&text[e..]);
        return Some((out, s + pad..s + pad));
    }
    // Lines touched: from the start of the first to the end of the last (a selection that
    // ends exactly at the start of a line does not touch that line).
    let first = line_start(text, s);
    let last_end = if e > s && text[..e].ends_with('\n') { e - 1 } else { e };
    let block_end = text[last_end..].find('\n').map_or(text.len(), |p| last_end + p);
    let mut out = String::with_capacity(text.len() + 16);
    out.push_str(&text[..first]);
    // (old start, old end, new start, change in length) of every touched line.
    let mut lines: Vec<(usize, usize, usize, isize)> = Vec::new();
    let mut changed = false;
    let mut pos = first;
    for (k, line) in text[first..block_end].split('\n').enumerate() {
        if k > 0 {
            out.push('\n');
            pos += 1;
        }
        let new_start = out.len();
        let delta: isize = if outdent {
            let strip = if line.starts_with('\t') {
                1
            } else {
                line.bytes().take(INDENT.len()).take_while(|&c| c == b' ').count()
            };
            out.push_str(&line[strip..]);
            -(strip as isize)
        } else if line.is_empty() {
            0
        } else {
            out.push_str(INDENT);
            out.push_str(line);
            INDENT.len() as isize
        };
        changed |= delta != 0;
        lines.push((pos, pos + line.len(), new_start, delta));
        pos += line.len();
    }
    out.push_str(&text[block_end..]);
    if !changed {
        return None;
    }
    let total: isize = lines.iter().map(|l| l.3).sum();
    let map = |p: usize| -> usize {
        match lines.iter().find(|l| l.0 <= p && p <= l.1) {
            Some(&(old_start, _, new_start, delta)) => {
                let off = p - old_start;
                new_start + if delta < 0 { off.saturating_sub((-delta) as usize) } else { off + delta as usize }
            }
            None => (p as isize + total).max(0) as usize,
        }
    };
    Some((out, map(s)..map(e)))
}

/// The text a copy button puts on the clipboard: the whole block, as stored.
pub fn copy_text(source: &str) -> &str {
    source
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(lang: &str, text: &str) -> Vec<(&'static str, String)> {
        highlight(lang, text)
            .into_iter()
            .map(|t| {
                (
                    match t.tok {
                        Tok::Keyword => "kw",
                        Tok::String => "str",
                        Tok::Number => "num",
                        Tok::Comment => "com",
                        Tok::Literal => "lit",
                        Tok::Type => "ty",
                        Tok::Removed => "rm",
                    },
                    text[t.range].to_string(),
                )
            })
            .collect()
    }

    #[test]
    fn language_list_matches_the_old_picker() {
        assert_eq!(LANGUAGES.len(), 32);
        assert_eq!(LANGUAGES[0].0, "dart");
        assert_eq!(effective_language(None), "dart");
        assert_eq!(effective_language(Some("  ")), "dart");
        assert_eq!(effective_language(Some("rust")), "rust");
        assert_eq!(effective_language(Some("klingon")), "klingon");
        assert_eq!(language_label(effective_language(Some("dataview"))), "dataview");
        assert!(highlight("dataview", "TABLE file.name FROM \"x\"").is_empty(), "unknown languages are not coloured");
        assert_eq!(language_label("sql"), "SQL");
        assert_eq!(language_label("zzz"), "zzz");
        let mut ids: Vec<_> = LANGUAGES.iter().map(|l| l.0).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 32);
    }

    #[test]
    fn highlights_comments_strings_numbers_and_keywords() {
        let t = toks("rust", "let x = 42; // answer\nlet s = \"a // b\";");
        assert_eq!(
            t,
            vec![
                ("kw", "let".into()),
                ("num", "42".into()),
                ("com", "// answer".into()),
                ("kw", "let".into()),
                ("str", "\"a // b\"".into()),
            ]
        );
    }

    #[test]
    fn block_comments_span_lines_and_unterminated_ones_run_to_the_end() {
        let t = toks("dart", "a /* x\ny */ b /* open");
        assert_eq!(t, vec![("com", "/* x\ny */".into()), ("com", "/* open".into())]);
    }

    #[test]
    fn python_triple_quotes_and_hash_comments() {
        let t = toks("python", "def f():\n    \"\"\"doc\nmore\"\"\"  # c\n    return None");
        assert_eq!(
            t,
            vec![
                ("kw", "def".into()),
                ("str", "\"\"\"doc\nmore\"\"\"".into()),
                ("com", "# c".into()),
                ("kw", "return".into()),
                ("lit", "None".into()),
            ]
        );
    }

    #[test]
    fn strings_stop_at_the_line_end_and_honour_escapes() {
        let t = toks("javascript", "'it\\'s' + \"open\nnext");
        assert_eq!(t[0], ("str", "'it\\'s'".into()));
        assert_eq!(t[1], ("str", "\"open".into()));
    }

    #[test]
    fn types_literals_and_case_insensitive_sql() {
        assert_eq!(toks("dart", "final Foo x = null;"), vec![("kw", "final".into()), ("ty", "Foo".into()), ("lit", "null".into())]);
        assert_eq!(toks("sql", "SELECT a From t WHERE x = 1 -- hi"), vec![
            ("kw", "SELECT".into()),
            ("kw", "From".into()),
            ("kw", "WHERE".into()),
            ("num", "1".into()),
            ("com", "-- hi".into()),
        ]);
    }

    #[test]
    fn json_xml_and_diff() {
        assert_eq!(toks("json", "{\"a\": [1, true, null]}"), vec![
            ("str", "\"a\"".into()),
            ("num", "1".into()),
            ("lit", "true".into()),
            ("lit", "null".into()),
        ]);
        let x = toks("xml", "<a href=\"u\">t</a><!-- c -->");
        assert_eq!(x[0], ("kw", "<a".into()));
        assert!(x.contains(&("str", "\"u\"".into())));
        assert!(x.contains(&("com", "<!-- c -->".into())));
        let d = toks("diff", "--- a\n+++ b\n@@ -1 +1 @@\n-old\n+new\n ctx");
        let kinds: Vec<_> = d.iter().map(|t| t.0).collect();
        assert_eq!(kinds, ["kw", "kw", "num", "rm", "str"]);
    }

    #[test]
    fn plain_languages_empty_and_huge_texts_give_no_tokens() {
        assert!(highlight("plaintext", "let x = 1").is_empty());
        assert!(highlight("markdown", "# t").is_empty());
        assert!(highlight("nope", "let x").is_empty());
        assert!(highlight("rust", "").is_empty());
        assert!(highlight("rust", &"let ".repeat(MAX_HIGHLIGHT_BYTES)).is_empty());
    }

    #[test]
    fn tokens_are_sorted_in_range_and_on_char_boundaries() {
        let text = "let é = \"ñandú\"; // 日本語\nfn 𝔸() {}";
        for lang in LANGUAGES.iter().map(|l| l.0) {
            let t = highlight(lang, text);
            let mut prev = 0;
            for tok in &t {
                assert!(tok.range.start >= prev && tok.range.end <= text.len() && tok.range.start < tok.range.end, "{lang}: {tok:?}");
                assert!(text.is_char_boundary(tok.range.start) && text.is_char_boundary(tok.range.end), "{lang}: {tok:?}");
                prev = tok.range.end;
            }
        }
    }

    #[test]
    fn enter_copies_the_indentation_and_deepens_after_a_bracket() {
        assert_eq!(newline_with_indent("    foo", 7), "\n    ");
        assert_eq!(newline_with_indent("    foo(", 8), "\n        ");
        assert_eq!(newline_with_indent("a\n\tb", 4), "\n\t");
        assert_eq!(newline_with_indent("", 0), "\n");
        // Only the indentation before the caret counts.
        assert_eq!(newline_with_indent("    foo", 2), "\n  ");
    }

    #[test]
    fn tab_inserts_to_the_next_stop_and_replaces_a_one_line_selection() {
        assert_eq!(indent_selection("", 0..0, false), Some(("    ".into(), 4..4)));
        assert_eq!(indent_selection("ab", 2..2, false), Some(("ab  ".into(), 4..4)));
        assert_eq!(indent_selection("abcd", 4..4, false), Some(("abcd    ".into(), 8..8)));
        assert_eq!(indent_selection("xAByz", 1..3, false), Some(("x   yz".into(), 4..4)));
    }

    #[test]
    fn tab_over_several_lines_indents_each_non_empty_line() {
        let (t, sel) = indent_selection("a\n\nb\nc", 0..4, false).unwrap();
        assert_eq!(t, "    a\n\n    b\nc");
        assert_eq!(sel, 4..12);
        // A selection ending at the start of a line leaves that line alone.
        let (t, _) = indent_selection("a\nb\n", 0..2, false).unwrap();
        assert_eq!(t, "    a\nb\n");
    }

    #[test]
    fn shift_tab_removes_up_to_one_level_and_keeps_the_caret_inside() {
        let (t, sel) = indent_selection("      x", 7..7, true).unwrap();
        assert_eq!(t, "  x");
        assert_eq!(sel, 3..3);
        let (t, sel) = indent_selection("  x", 1..1, true).unwrap();
        assert_eq!(t, "x");
        assert_eq!(sel, 0..0);
        let (t, _) = indent_selection("\tx\n    y\nz", 0..9, true).unwrap();
        assert_eq!(t, "x\ny\nz");
        assert_eq!(indent_selection("x\ny", 0..3, true), None);
    }
}
