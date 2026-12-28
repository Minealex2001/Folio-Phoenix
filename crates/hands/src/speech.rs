//! The voice of the system.

use std::ops::Range;

use crate::{Failed, sys, told};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Voice {
    pub id: String,
    pub name: String,
    /// `es-ES`, `ca`…
    pub lang: String,
}

/// The voices of the computer.
pub fn voices() -> Vec<Voice> {
    let mut all = sys::voices();
    all.sort_by(|a, b| (&a.lang, &a.name).cmp(&(&b.lang, &b.name)));
    all
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Speed {
    Slow,
    #[default]
    Normal,
    Fast,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct How {
    /// The `id` of a [`Voice`]; `None` (or one that is no longer there): the best for `lang`.
    pub voice: Option<String>,
    /// The language of the text: `es`, `pt-BR`…
    pub lang: String,
    pub speed: Speed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    /// This word begins now: bytes of the text given to [`Speaker::say`]. Some voices never say it.
    Word(Range<usize>),
    /// All said, or broken half way: nothing more comes. Not sent after [`Speaker::stop`].
    End,
}

pub(crate) type On = Box<dyn Fn(Said) + Send + Sync>;

/// `true` while it may still call: held during each call, so that nothing comes once `stop` returns.
#[cfg(any(windows, target_os = "macos"))]
pub(crate) type Alive = std::sync::Arc<std::sync::Mutex<bool>>;

/// One voice speaking; it goes quiet when dropped.
#[derive(Default)]
pub struct Speaker(sys::Mouth);

impl Speaker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts saying `text` and returns, silencing what it was saying. `on` is called from another thread, or from the
    /// main one in macOS: it must return soon, and not call this speaker with a [`Said::Word`]. [`Failed::NotHere`]: there is no speech, or no voice for that language.
    pub fn say(&self, text: &str, how: &How, on: impl Fn(Said) + Send + Sync + 'static) -> Result<(), Failed> {
        self.0.stop();
        if text.trim().is_empty() {
            on(Said::End);
            return Ok(());
        }
        folio_log::debug("hands: speaking", &[("bytes", text.len().into())]);
        told("hands: it was not said", self.0.say(text, how, Box::new(on)))
    }

    /// Quiet at once. Nothing is called for that text any more.
    pub fn stop(&self) {
        self.0.stop();
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        self.0.stop();
    }
}

/// The voice for a language: the one asked for, one of the same country, the one of `home` (the system's own
/// language), or any that speaks it.
#[cfg_attr(not(any(windows, target_os = "macos", target_os = "linux")), allow(dead_code))]
pub(crate) fn pick<'a>(all: &'a [Voice], how: &How, home: &str) -> Option<&'a Voice> {
    let tag = |s: &str| s.replace('_', "-").to_lowercase();
    let main = |s: &str| tag(s).split('-').next().unwrap_or("").to_string();
    let (lang, home) = (tag(&how.lang), tag(home));
    let same: Vec<&Voice> = all.iter().filter(|v| main(&v.lang) == main(&lang)).collect();
    let country = |c: &str| same.iter().copied().find(|v| tag(&v.lang) == c);
    (how.voice.as_ref().and_then(|id| all.iter().find(|v| v.id == *id)))
        .or_else(|| country(&lang))
        .or_else(|| country(&home))
        // «es» is «es-ES» before it is «es-419».
        .or_else(|| country(&format!("{0}-{0}", main(&lang))))
        .or_else(|| same.first().copied())
}

/// The word at a byte of the text, or the next one.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(crate) fn word_at(text: &str, at: usize) -> Option<Range<usize>> {
    words(text).find(|w| w.end > at)
}

/// What there is between spaces, if something of it is said: `¿Qué` and `12:30`, but not `—`.
pub(crate) fn words(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    let mut from = 0;
    std::iter::from_fn(move || {
        loop {
            let rest = &text[from..];
            let start = from + rest.find(|c: char| !c.is_whitespace())?;
            let end = text[start..].find(char::is_whitespace).map_or(text.len(), |n| start + n);
            from = end;
            if text[start..end].contains(char::is_alphanumeric) {
                return Some(start..end);
            }
        }
    })
}

/// The byte of a place that the system counts in UTF-16.
#[cfg_attr(not(any(windows, target_os = "macos", test)), allow(dead_code))]
pub(crate) fn byte_of(text: &str, utf16: usize) -> usize {
    let mut n = 0;
    for (i, c) in text.char_indices() {
        if n >= utf16 {
            return i;
        }
        n += c.len_utf16();
    }
    text.len()
}

/// The text in pieces that end where a sentence does, so that a long one does not make wait.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(crate) fn chunks(text: &str) -> Vec<Range<usize>> {
    let (mut out, mut from, mut last) = (Vec::new(), 0, ' ');
    for (i, c) in text.char_indices() {
        let long = i - from;
        if c.is_whitespace() && ((long > 60 && ".?!…:\n".contains(last)) || long > 600) {
            out.push(from..i);
            from = i;
        }
        last = c;
    }
    out.push(from..text.len());
    out.retain(|r| words(&text[r.clone()]).next().is_some());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_and_their_bytes() {
        let t = "¿Qué  tal? — 😀 12:30\nañil";
        let w: Vec<&str> = words(t).map(|r| &t[r]).collect();
        assert_eq!(w, ["¿Qué", "tal?", "12:30", "añil"]);
        assert_eq!(word_at(t, 0).map(|r| &t[r]), Some("¿Qué"));
        assert_eq!(word_at(t, t.find('—').unwrap()).map(|r| &t[r]), Some("12:30"));
        assert_eq!(word_at(t, t.len()), None);
        for (i, _) in t.char_indices() {
            assert_eq!(byte_of(t, t[..i].encode_utf16().count()), i);
        }
        assert_eq!(byte_of(t, 999), t.len());
    }

    #[test]
    fn pieces() {
        let t = "Una frase con su punto y aparte, que ya pasa de sesenta letras en total. Otra. Y ésta — la última.";
        assert_eq!(chunks(t).iter().map(|r| t[r.clone()].trim()).collect::<Vec<_>>(), [&t[..72], &t[73..]]);
        let long = "palabra ".repeat(400);
        let c = chunks(&long);
        assert!(c.len() > 4 && c.windows(2).all(|w| w[0].end == w[1].start));
        assert!(chunks("  — ").is_empty());
    }

    #[test]
    fn the_voice_for_a_language() {
        let v = |id: &str, lang: &str| Voice { id: id.into(), name: id.into(), lang: lang.into() };
        let all = [v("1", "en-US"), v("2", "es-419"), v("3", "es-ES"), v("4", "es-MX"), v("5", "pt_BR")];
        let get = |voice: Option<&str>, lang: &str, home: &str| pick(&all, &How { voice: voice.map(Into::into), lang: lang.into(), ..Default::default() }, home).map(|v| v.id.clone());
        assert_eq!(get(None, "es", "es-MX").as_deref(), Some("4"));
        assert_eq!(get(None, "es", "en-US").as_deref(), Some("3"));
        assert_eq!(get(None, "pt-BR", "").as_deref(), Some("5"));
        assert_eq!(get(None, "en-GB", "").as_deref(), Some("1"));
        assert_eq!(get(Some("1"), "es", "").as_deref(), Some("1"));
        assert_eq!(get(Some("gone"), "es", "").as_deref(), Some("3"));
        assert_eq!(get(None, "eu", "es-ES"), None);
    }

    /// `FOLIO_TEST_SPEAK=1`: with the real voice, aloud. Not in macOS, whose voice needs the main thread:
    /// there, `cargo run -p folio-hands --example hands say …`.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn it_speaks() {
        if std::env::var_os("FOLIO_TEST_SPEAK").is_none() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let text = "Hola, son las 12:30 & <esto> es una prueba.\n.\nAdiós.";
        let s = Speaker::new();
        let how = How { lang: "es".into(), ..Default::default() };
        let t = tx.clone();
        s.say(text, &how, move |x| t.send(x).unwrap()).unwrap();
        let mut heard = Vec::new();
        loop {
            match rx.recv_timeout(std::time::Duration::from_secs(20)).expect("it never ended") {
                Said::Word(r) => heard.push(&text[r]),
                Said::End => break,
            }
        }
        assert_eq!(heard, words(text).map(|r| &text[r]).collect::<Vec<_>>());
        s.say(&"Una frase muy larga. ".repeat(30), &how, move |x| tx.send(x).unwrap()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1500));
        s.stop();
        while rx.try_recv().is_ok() {}
        assert!(rx.recv_timeout(std::time::Duration::from_secs(1)).is_err(), "something came after stop");
    }
}
