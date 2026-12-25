//! A published page (C8): a copy of a page, with its subpages if asked, that people open in a browser. It is a
//! list of files: number 0 is the [`Manifest`], then one HTML body per page, the pictures and attachments, and, if
//! it may be copied, [`Manifest::copy`].
//!
//! - **Anyone**: the files go as they are, out of the encryption. The server reads them, and so does everybody.
//! - **Only with the link**: each file is AES-256-GCM (the browser's own cipher: the page that opens it is a
//!   few lines of script) with a random key that goes in the link after the `#`, where browsers do not send it:
//!   `nonce (12) || ciphertext || tag (16)`, AD `"folio-cloud/page/v1\0" slug "\0" n` with `n` in decimal; the nonce is
//!   derived from the key, the AD and the file's SHA-256. HTML and the
//!   manifest are filled with spaces up to a multiple of 4 KiB. The server sees how many files there are and their sizes.
//!
//! The HTML is not trusted by anyone: [`render`] takes only what Folio writes, a few tags with no styles or
//! scripts, and refuses the rest. The page that opens a private one does the same in the browser.

use aes_gcm::aead::{Aead as _, KeyInit as _, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::account::AccountKey;
use crate::crypto::{self, KeyError, WRAP_OVERHEAD};

/// The most files of a page, and the most bytes of each.
pub const MAX_FILES: usize = 2000;
pub const MAX_FILE: usize = 32 * 1024 * 1024;
/// The same of the manifest and of each HTML.
pub const MAX_TEXT: usize = 8 * 1024 * 1024;
/// What [`seal`] adds.
pub const SEAL_OVERHEAD: usize = 12 + 16;
pub const MAX_SLUG: usize = 48;
const PAD: usize = 4096;
const AD: &[u8] = b"folio-cloud/page/v1\0";
const ABOUT_AD: &[u8] = b"folio-cloud/page-about/v1\0";
const ABOUT: usize = 1024;
/// The size of a sealed [`About`].
pub const ABOUT_LEN: usize = ABOUT + WRAP_OVERHEAD;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub lang: String,
    /// Who publishes it, if they want it said.
    #[serde(default)]
    pub author: Option<String>,
    /// The file with the pages as blocks, for somebody to make theirs in their Folio.
    #[serde(default)]
    pub copy: Option<u32>,
    /// Parents before children; the first is the one published.
    pub pages: Vec<PageCard>,
    /// What each file is, from number 1 on.
    pub files: Vec<FileCard>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageCard {
    pub title: String,
    #[serde(default)]
    pub emoji: Option<String>,
    /// In `pages`.
    #[serde(default)]
    pub parent: Option<u32>,
    pub file: u32,
    #[serde(default)]
    pub toc: Vec<Heading>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Heading {
    /// 1 to 3.
    pub level: u8,
    pub text: String,
    /// The `id` of its anchor.
    pub id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileCard {
    #[serde(default)]
    pub name: String,
    pub mime: String,
}

pub const HTML: &str = "text/html";

impl Manifest {
    /// Is it one of `n` files that says nothing out of place?
    pub fn is_sound(&self, n: usize) -> bool {
        let line = |s: &str, max: usize| s.len() <= max && !s.chars().any(char::is_control);
        self.files.len() + 1 == n
            && !self.pages.is_empty()
            && line(&self.lang, 8)
            && self.author.as_deref().is_none_or(|a| line(a, 240))
            && self.copy.is_none_or(|c| c > 0 && (c as usize) < n)
            && self.files.iter().all(|f| line(&f.name, 1024) && line(&f.mime, 100) && f.mime.is_ascii())
            && self.pages.iter().enumerate().all(|(i, p)| {
                line(&p.title, 4096)
                    && p.emoji.as_deref().is_none_or(|e| line(e, 64))
                    && (if i == 0 { p.parent.is_none() } else { p.parent.is_some_and(|q| (q as usize) < i) })
                    && self.file(p.file).is_some_and(|f| f.mime == HTML)
                    && p.toc.iter().all(|h| line(&h.text, 4096) && is_id(&h.id))
            })
    }

    pub fn file(&self, n: u32) -> Option<&FileCard> {
        self.files.get((n as usize).checked_sub(1)?)
    }
}

/// What this account keeps of a page it published, for its own devices.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct About {
    pub title: String,
    /// The page's id in its notebook.
    pub page: String,
    pub subpages: bool,
    /// It may be copied.
    pub copy: bool,
    /// It says who published it.
    pub author: Option<String>,
    /// Update it by itself when it changes.
    pub auto: bool,
    /// Of what was published, to know whether the page changed since.
    #[serde(with = "serde_bytes")]
    pub sum: Vec<u8>,
    /// The key of the link, of a private one.
    #[serde(with = "serde_bytes")]
    pub key: Vec<u8>,
}

fn about_ad(account: Uuid, id: Uuid) -> Vec<u8> {
    [ABOUT_AD, account.as_bytes(), id.as_bytes()].concat()
}

impl About {
    pub fn seal(&self, ak: &AccountKey, account: Uuid, id: Uuid) -> Result<Vec<u8>, KeyError> {
        let cut = |n: usize| -> Result<Vec<u8>, KeyError> {
            let a = About { title: self.title.chars().take(n).collect(), ..self.clone() };
            let mut b = Vec::new();
            ciborium::into_writer(&a, &mut b).map_err(|_| KeyError::Malformed)?;
            Ok(b)
        };
        let mut body = cut(120)?;
        if body.len() + 2 > ABOUT {
            body = cut(20)?;
        }
        if body.len() + 2 > ABOUT {
            return Err(KeyError::Malformed);
        }
        let mut plain = (body.len() as u16).to_be_bytes().to_vec();
        plain.extend_from_slice(&body);
        plain.resize(ABOUT, 0);
        Ok(crypto::wrap(&ak.page_key(account, id), &about_ad(account, id), &plain))
    }

    pub fn open(ak: &AccountKey, account: Uuid, id: Uuid, sealed: &[u8]) -> Result<About, KeyError> {
        let plain = ak.try_each(|ak| crypto::unwrap(&ak.page_key(account, id), &about_ad(account, id), sealed, ABOUT))?;
        let n = u16::from_be_bytes([plain[0], plain[1]]) as usize;
        ciborium::from_reader(plain.get(2..2 + n).ok_or(KeyError::Malformed)?).map_err(|_| KeyError::Malformed)
    }
}

// ------------------------------------------------------------------ the address

/// A slug the server takes: letters without accents, digits and hyphens between them.
pub fn is_slug(s: &str) -> bool {
    (3..=MAX_SLUG).contains(&s.len()) && !s.starts_with('-') && !s.ends_with('-') && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A slug from a title; empty if nothing of it can be in one.
pub fn slug_of(title: &str) -> String {
    let mut out = String::new();
    for c in title.to_lowercase().chars() {
        let plain = match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' => "a",
            'é' | 'è' | 'ë' | 'ê' => "e",
            'í' | 'ì' | 'ï' | 'î' => "i",
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => "o",
            'ú' | 'ù' | 'ü' | 'û' => "u",
            'ñ' => "n",
            'ç' => "c",
            'ß' => "ss",
            c if c.is_ascii_alphanumeric() => {
                out.push(c);
                continue;
            }
            // (Part of the letter before, when they come apart.)
            '\u{300}'..='\u{36f}' => continue,
            _ if out.is_empty() || out.ends_with('-') => continue,
            _ => "-",
        };
        out.push_str(plain);
    }
    out.truncate(MAX_SLUG);
    out.trim_matches('-').to_string()
}

/// The slug of a private page: nobody guesses it.
pub fn random_slug() -> String {
    const ABC: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";
    crypto::random::<14>().iter().map(|b| ABC[(b & 31) as usize] as char).collect()
}

/// The address of a published page, taken apart: where its files are (`…/slug`), its slug and the key of a private one.
#[derive(Clone, PartialEq, Eq)]
pub struct Link {
    pub base: String,
    pub slug: String,
    pub key: Option<Zeroizing<[u8; 32]>>,
}

impl Link {
    pub fn parse(s: &str) -> Option<Link> {
        let s = s.trim();
        let (url, frag) = s.split_once('#').unwrap_or((s, ""));
        let url = url.split('?').next()?.trim_end_matches('/');
        let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
        let mut parts = rest.split('/');
        let host = parts.next().filter(|h| !h.is_empty() && !h.contains(['@', '\\', ' ']))?;
        let mut path: Vec<&str> = parts.collect();
        let mut base = url[..url.len() - rest.len() + host.len()].to_string();
        if path.first() == Some(&"p") {
            path.remove(0);
            base.push_str("/p");
        }
        // (`/slug/3`, one of its subpages: it is still that page.)
        let slug = path.first().copied().filter(|s| is_slug(s))?.to_string();
        if path.len() > 2 {
            return None;
        }
        let key = frag.split('.').next().unwrap_or_default();
        let key = match crypto::unb64url(key).and_then(|k| <[u8; 32]>::try_from(k).ok()) {
            Some(k) => Some(Zeroizing::new(k)),
            // An anchor inside a public one; what looks like a key cut short is not an address.
            None if key.len() >= 40 => return None,
            None => None,
        };
        Some(Link { base: format!("{base}/{slug}"), slug, key })
    }
}

/// `base`: where the server says its pages are, with its slash.
pub fn address(base: &str, slug: &str, key: &[u8]) -> String {
    let end = if key.is_empty() { String::new() } else { format!("#{}", crypto::b64url(key)) };
    format!("{base}{slug}{end}")
}

// ------------------------------------------------------------------ sealing

fn ad(slug: &str, n: u32) -> Vec<u8> {
    [AD, slug.as_bytes(), b"\0", n.to_string().as_bytes()].concat()
}

pub fn seal(key: &[u8; 32], slug: &str, n: u32, data: &[u8]) -> Vec<u8> {
    // The same file in the same place gives the same bytes, so that an update sends only what changed. Another content,
    // another nonce: it comes from all of it, with the key.
    let sum = Sha256::digest(data);
    let nonce = crypto::hkdf32(key, b"folio-cloud/page/nonce/v1", &[&ad(slug, n), &sum]);
    let nonce: [u8; 12] = nonce[..12].try_into().expect("twelve of its bytes");
    let c = Aes256Gcm::new(key.into());
    let sealed = c.encrypt(&Nonce::from(nonce), Payload { msg: data, aad: &ad(slug, n) }).expect("a file is far below the limit of the cipher");
    [&nonce[..], &sealed].concat()
}

pub fn open(key: &[u8; 32], slug: &str, n: u32, sealed: &[u8]) -> Result<Vec<u8>, KeyError> {
    let (nonce, body) = sealed.split_at_checked(12).ok_or(KeyError::Malformed)?;
    let nonce: [u8; 12] = nonce.try_into().map_err(|_| KeyError::Malformed)?;
    Aes256Gcm::new(key.into()).decrypt(&Nonce::from(nonce), Payload { msg: body, aad: &ad(slug, n) }).map_err(|_| KeyError::Open)
}

/// Fill a text with spaces, which mean nothing at the end of JSON or HTML.
pub fn pad(mut text: Vec<u8>) -> Vec<u8> {
    text.resize(text.len().max(1).next_multiple_of(PAD), b' ');
    text
}

// ------------------------------------------------------------------ the HTML

/// Where a link or a picture of the HTML goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To<'a> {
    /// `page-3`, `page-3#id`: a page of the manifest.
    Page(u32, &'a str),
    /// `file-5`.
    File(u32),
}

const TAGS: &[&str] = &[
    "p", "h1", "h2", "h3", "div", "span", "br", "hr", "strong", "em", "s", "u", "code", "pre", "mark", "small", "a", "img", "figure", "figcaption", "blockquote", "table", "tr", "th", "td", "ul", "li",
];
const VOID: &[&str] = &["br", "hr", "img"];
/// Far more than Folio nests.
const DEEPEST: usize = 256;

fn is_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 200 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b))
}

fn number(s: &str) -> Option<u32> {
    (!s.is_empty() && s.len() <= 6 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok())?
}

fn target(v: &str) -> Option<To<'_>> {
    if let Some(n) = v.strip_prefix("file-") {
        return number(n).map(To::File);
    }
    let (n, id) = v.strip_prefix("page-")?.split_once('#').unwrap_or((v.strip_prefix("page-")?, ""));
    (id.is_empty() || is_id(id)).then_some(To::Page(number(n)?, id))
}

/// An address out of Folio that a published page may link to.
pub fn is_outside(v: &str) -> bool {
    let l = v.to_ascii_lowercase();
    ["https://", "http://", "mailto:"].iter().any(|s| l.starts_with(s)) && !v.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// The HTML of a page as it is shown: each [`To`] becomes the address `go` gives it. `None`: it is not something
/// Folio writes (another tag or attribute, one left open…), and none of it is shown.
pub fn render(html: &str, go: &dyn Fn(To) -> Option<String>) -> Option<String> {
    let mut out = String::with_capacity(html.len() + html.len() / 8);
    let mut open: Vec<&str> = Vec::new();
    let mut rest = html;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        let name_len = |s: &str| s.bytes().take_while(|b| b.is_ascii_lowercase() || b.is_ascii_digit()).count();
        if let Some(end) = rest.strip_prefix('/') {
            let n = name_len(end);
            let name = &end[..n];
            if open.pop() != Some(name) {
                return None;
            }
            rest = end[n..].strip_prefix('>')?;
            out.push_str("</");
            out.push_str(name);
            out.push('>');
            continue;
        }
        let n = name_len(rest);
        let name = TAGS.iter().find(|t| **t == &rest[..n])?;
        rest = &rest[n..];
        out.push('<');
        out.push_str(name);
        let mut seen: Vec<&str> = Vec::new();
        loop {
            if let Some(r) = rest.strip_prefix('>') {
                rest = r;
                break;
            }
            rest = rest.strip_prefix(' ')?;
            let n = rest.bytes().take_while(u8::is_ascii_lowercase).count();
            let attr = &rest[..n];
            rest = rest[n..].strip_prefix("=\"")?;
            let end = rest.find('"')?;
            let v = &rest[..end];
            rest = &rest[end + 1..];
            if v.contains(['<', '>']) || seen.contains(&attr) {
                return None;
            }
            seen.push(attr);
            let shown = match (*name, attr) {
                (_, "class") if v.len() <= 100 && v.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b' ' || b == b'-') => v.to_string(),
                ("a", "id") if is_id(v) => v.to_string(),
                ("a", "href") => match target(v) {
                    Some(t) => go(t)?,
                    // (`&amp;` and the rest stay as they are: it is still written inside an attribute.)
                    None if is_outside(v) => format!("{v}\" target=\"_blank\" rel=\"noreferrer nofollow ugc"),
                    None => return None,
                },
                ("img", "src") => match target(v)? {
                    t @ To::File(_) => go(t)?,
                    To::Page(..) => return None,
                },
                ("img", "alt") | ("pre", "title") => v.to_string(),
                ("img", "width" | "height") if number(v).is_some() => v.to_string(),
                _ => return None,
            };
            out.push(' ');
            out.push_str(attr);
            out.push_str("=\"");
            out.push_str(&shown);
            out.push('"');
        }
        out.push('>');
        if !VOID.contains(name) {
            open.push(name);
            if open.len() > DEEPEST {
                return None;
            }
        }
    }
    out.push_str(rest);
    open.is_empty().then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn go(t: To) -> Option<String> {
        match t {
            To::Page(n, "") => Some(format!("/x/{n}")),
            To::Page(n, id) => Some(format!("/x/{n}#{id}")),
            To::File(n) => (n < 10).then(|| format!("/x/f/{n}")),
        }
    }

    #[test]
    fn what_folio_writes_is_shown_and_its_links_lead_somewhere() {
        let h = r#"<h1>A &lt;b&gt;</h1><a id="k-1"></a><p class="d2">x<br><a href="page-2#k-1" class="mention">y</a> <a href="https://e.org/?a=1&amp;b=2">z</a></p><figure><img alt="a &quot;b&quot;" src="file-3" width="10"></figure>"#;
        let r = render(h, &go).unwrap();
        assert!(r.contains(r#"href="/x/2#k-1""#) && r.contains(r#"src="/x/f/3""#) && r.contains(r#"href="https://e.org/?a=1&amp;b=2" target="_blank" rel="noreferrer nofollow ugc""#), "{r}");
        assert_eq!(render("sin nada 3 > 2", &go).as_deref(), Some("sin nada 3 > 2"));
    }

    #[test]
    fn anything_else_is_not_shown_at_all() {
        for bad in [
            "<script>1</script>",
            "<p onclick=\"x\">a</p>",
            "<p style=\"position:fixed\">a</p>",
            "<a href=\"javascript:x\">a</a>",
            "<a href=\"JavaScript:x\">a</a>",
            "<a href=\"//e.org\">a</a>",
            "<a href=\"page-1#a b\">a</a>",
            "<a href=\"https://e.org\nx\">a</a>",
            "<img src=\"https://e.org/x.png\">",
            "<img src=\"file-30\">",
            "<img src=file-1>",
            "<p>a",
            "a</p>",
            "<p><div></p></div>",
            "<!-- -->",
            "<P>a</P>",
            "<p class=\"a\" class=\"b\">a</p>",
            "<p\tclass=\"a\">a</p>",
            "<form action=\"https://e.org\"></form>",
            "<svg></svg>",
            "<",
            "<p",
            "<p class=\"",
        ] {
            assert_eq!(render(bad, &go), None, "{bad}");
        }
        assert!(render(&"<div>".repeat(300), &go).is_none());
    }

    #[test]
    fn a_file_opens_only_with_its_key_in_its_place() {
        let k = crypto::random::<32>();
        let s = seal(&k, "abc", 2, b"hola");
        assert_eq!(s.len(), 4 + SEAL_OVERHEAD);
        assert_eq!(open(&k, "abc", 2, &s).unwrap(), b"hola");
        assert!(open(&k, "abd", 2, &s).is_err() && open(&k, "abc", 3, &s).is_err() && open(&crypto::random::<32>(), "abc", 2, &s).is_err() && open(&k, "abc", 2, b"x").is_err());
        assert_eq!((pad(vec![b'a'; 5]).len(), pad(Vec::new()).len()), (4096, 4096));
    }

    #[test]
    fn the_card_is_for_this_account() {
        let (ak, acc, id) = (AccountKey::generate(), Uuid::from_bytes([1; 16]), Uuid::from_bytes([2; 16]));
        let a = About { title: "á".repeat(300), page: "p".repeat(60), key: vec![7; 32], sum: vec![8; 32], author: Some("Ana".into()), ..Default::default() };
        let s = a.seal(&ak, acc, id).unwrap();
        assert_eq!(s.len(), ABOUT_LEN);
        let b = About::open(&ak, acc, id, &s).unwrap();
        assert_eq!((b.title.chars().count(), b.key, b.author), (120, vec![7; 32], Some("Ana".into())));
        assert!(About::open(&AccountKey::generate(), acc, id, &s).is_err() && About::open(&ak, acc, acc, &s).is_err());
    }

    #[test]
    fn slugs_come_from_titles() {
        for (t, s) in [("Cometa — app de viajes", "cometa-app-de-viajes"), ("¡Ñandú, 2ª ed.!", "nandu-2-ed"), ("日本", ""), ("  a  ", "a"), ("Straße", "strasse")] {
            assert_eq!(slug_of(t), s, "{t}");
        }
        assert!(slug_of(&"palabra ".repeat(20)).len() <= MAX_SLUG);
        assert!(is_slug("a-1") && is_slug(&random_slug()) && !is_slug("ab") && !is_slug("-abc") && !is_slug("Abc") && !is_slug("a/b"));
    }

    #[test]
    fn an_address_is_taken_apart() {
        let k = crypto::random::<32>();
        let own = Link::parse(&address("https://paginas.example.org/", "a-b-c", &k[..])).unwrap();
        assert!(own.base == "https://paginas.example.org/a-b-c" && own.slug == "a-b-c" && own.key.unwrap() == k);
        let l = Link::parse(" http://10.0.0.2:23650/p/viaje/3?x=1#titulo ").unwrap();
        assert!(l.base == "http://10.0.0.2:23650/p/viaje" && l.key.is_none());
        let cut = address("https://e.org/", "a-b-c", &k[..31]);
        for bad in ["", "ftp://e.org/abc", "https://e.org", "https://e.org/", "https://e.org/i#a.b", "https://a@b/abc", "https://e.org/abc/f/1", &cut] {
            assert!(Link::parse(bad).is_none(), "{bad}");
        }
    }
}
