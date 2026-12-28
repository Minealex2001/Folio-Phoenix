//! What is said to Speech Dispatcher and what it answers (SSIP:
//! `https://htmlpreview.github.io/?https://github.com/brailcom/speechd/blob/master/doc/ssip.html`).

use std::ops::Range;

use crate::Voice;
use crate::speech::words;

/// The text as SSML with a mark before each word, which it says when it gets there, each piece ready to follow a
/// `SPEAK`; and the words. One piece per sentence: eSpeak loses the mark of the first word of the ones after.
pub(crate) fn messages(text: &str) -> (Vec<String>, Vec<Range<usize>>) {
    let all: Vec<Range<usize>> = words(text).collect();
    let mut out = Vec::new();
    let (mut piece, mut from) = (String::new(), 0);
    for (i, w) in all.iter().enumerate() {
        escape(&text[from..w.start], &mut piece);
        piece.push_str(&format!("<mark name=\"{i}\"/>"));
        escape(&text[w.clone()], &mut piece);
        from = w.end;
        if all.get(i + 1).is_none_or(|n| ends(text, w, n)) {
            out.push(whole(std::mem::take(&mut piece)));
        }
    }
    (out, all)
}

/// A sentence ends between these two words: another line, or a full stop that is not the one of «Sr.».
fn ends(text: &str, w: &Range<usize>, next: &Range<usize>) -> bool {
    let word = text[w.clone()].trim_end_matches(['"', '\'', '»', '”', ')']);
    let bare = word.trim_end_matches(['.', '?', '!', '…']);
    let begins = |c: char| c.is_uppercase() || c.is_numeric() || "¿¡«“\"(".contains(c);
    text[w.end..next.start].contains('\n') || (bare != word && (word.ends_with(['?', '!', '…']) || bare.chars().count() > 3) && text[next.clone()].starts_with(begins))
}

fn whole(piece: String) -> String {
    // A dot at the beginning of a line would end the message.
    format!("<speak>{piece}</speak>").replace("\n.", "\n..").replace('\n', "\r\n") + "\r\n.\r\n"
}

fn escape(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\n' => out.push('\n'),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
}

/// `249-Spanish (Spain)\tes\tnone`
pub(crate) fn voice(line: &str, module: &str) -> Option<Voice> {
    let mut p = line.split('\t');
    let (name, lang) = (p.next()?.trim(), p.next()?.trim());
    // eSpeak repeats each voice with each of its hundred timbres («Spanish (Spain)+grandma»).
    (!name.is_empty() && !lang.is_empty() && !name.contains('+')).then(|| Voice { id: format!("{module}/{name}"), name: name.to_string(), lang: lang.to_string() })
}

#[derive(Debug, Default, PartialEq)]
pub(crate) enum Event {
    #[default]
    Other,
    Mark(usize),
    /// One of the pieces is said.
    End,
    /// Silenced by somebody else (a screen reader): there will be no more.
    Cut,
}

/// A whole answer: its code and its lines.
pub(crate) fn event(code: u16, lines: &[String]) -> Event {
    match code {
        700 => lines.get(2).and_then(|m| m.parse().ok()).map_or(Event::Other, Event::Mark),
        702 => Event::End,
        703 => Event::Cut,
        _ => Event::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_with_marks() {
        let (m, w) = messages("Hola <b> & tú\n.fin\n.\n¿Va el Sr. García? Sí.\u{1}");
        assert_eq!(m.len(), 4, "{m:?}");
        assert_eq!(m[0], "<speak><mark name=\"0\"/>Hola <mark name=\"1\"/>&lt;b&gt; &amp; <mark name=\"2\"/>tú</speak>\r\n.\r\n");
        assert_eq!(m[1], "<speak>\r\n<mark name=\"3\"/>.fin</speak>\r\n.\r\n");
        assert!(m[2].starts_with("<speak>\r\n..\r\n<mark name=\"4\"/>¿Va") && m[2].contains("García?</speak>"));
        assert_eq!(w[..4], [0..4, 5..8, 11..14, 15..19]);
        assert_eq!(w.len(), 9);
        assert_eq!(messages("Cuesta 3.50 euros. y ya"), (vec![messages("Cuesta 3.50 euros. y ya").0[0].clone()], vec![0..6, 7..11, 12..18, 19..20, 21..23]));
    }

    #[test]
    fn answers() {
        let l = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(event(700, &l(&["1", "2", "14", "INDEX MARK"])), Event::Mark(14));
        assert_eq!((event(701, &[]), event(702, &[]), event(703, &[])), (Event::Other, Event::End, Event::Cut));
        let v = voice("Spanish (Spain)\tes\tnone", "espeak-ng").unwrap();
        assert_eq!((v.id.as_str(), v.lang.as_str()), ("espeak-ng/Spanish (Spain)", "es"));
        assert!(voice("x", "m").is_none() && voice("Spanish (Spain)+grandma\tes\tnone", "m").is_none());
    }
}
