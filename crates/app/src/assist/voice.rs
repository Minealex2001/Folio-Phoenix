//! What Quill says aloud: an order's short answer, or a whole one while it is still being written, sentence by sentence, and
//! how far it has gone, for the words to light up.

use std::collections::VecDeque;
use std::ops::Range;
use std::time::Duration;

use folio_hands::{How, Said, Speaker, Speed};
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::{Context, Task};

use super::view::Pill;
use crate::quill::answer_text::{self, Para, ParaKind};

/// A paragraph and a byte of it.
pub type At = (usize, usize);

#[derive(Default)]
pub struct Mouth {
    speaker: Speaker,
    queue: VecDeque<(At, String)>,
    /// What is being said, with where it is.
    now: Option<(At, usize)>,
    /// Up to where the answer was given.
    next: At,
    /// Nothing more will be given.
    whole: bool,
    on: bool,
    /// Of the answer (its words light up), not of an order.
    answer: bool,
    /// This voice tells its words.
    words: bool,
    pub lit: Option<At>,
    /// Each thing said, so that what came late of another is not taken for this one.
    run: u64,
    _hear: Option<Task<()>>,
}

impl Mouth {
    pub fn on(&self) -> bool {
        self.on
    }

    pub fn hush(&mut self) {
        if self.on {
            self.speaker.stop();
        }
        *self = Self { run: self.run + 1, speaker: std::mem::take(&mut self.speaker), ..Self::default() };
    }
}

/// The end of the sentence that begins at `s`, if it is there. `whole`: nothing more comes after `s`.
fn sentence(s: &str, whole: bool) -> Option<usize> {
    let mut it = s.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        // (not «10.000» nor «1. », and enough to sound like something)
        if matches!(c, '.' | '!' | '?' | '…' | ':' | ';') && i >= 12 && it.peek().is_some_and(|(_, n)| n.is_whitespace()) {
            return Some(i + c.len_utf8());
        }
    }
    (whole && !s.trim().is_empty()).then_some(s.len())
}

/// The pieces of `paras` from `from` that can already be said, and up to where they go. The marks of the sources are not said.
fn pieces(paras: &[Para], mut from: At, whole: bool) -> (Vec<(At, String)>, At) {
    let mut out = Vec::new();
    while let Some(p) = paras.get(from.0) {
        let mut text = p.text.clone();
        for (r, _) in &p.cites {
            text.replace_range(r.clone(), &" ".repeat(r.len()));
        }
        let ended = whole || from.0 + 1 < paras.len();
        while let Some(n) = sentence(&text[from.1..], ended) {
            out.push((from, text[from.1..from.1 + n].to_string()));
            from.1 += n;
        }
        if !ended {
            break;
        }
        from = (from.0 + 1, 0);
    }
    (out, from)
}

impl Pill {
    /// Something short.
    pub(super) fn say(&mut self, text: String, cx: &mut Context<Self>) {
        self.mouth.hush();
        self.mouth.on = true;
        self.mouth.whole = true;
        self.mouth.queue.push_back(((0, 0), text));
        self.say_next(cx);
    }

    /// The answer so far; `over`: it is all.
    pub(super) fn say_answer(&mut self, text: &str, over: bool, cx: &mut Context<Self>) {
        let paras: Vec<Para> = answer_text::parse(text);
        let (new, next) = pieces(&paras, self.mouth.next, over);
        self.mouth.answer = true;
        self.mouth.next = next;
        self.mouth.whole = over;
        self.mouth.queue.extend(new);
        if self.mouth.now.is_none() && !self.mouth.queue.is_empty() {
            self.mouth.on = true;
            self.say_next(cx);
        }
    }

    fn say_next(&mut self, cx: &mut Context<Self>) {
        let m = &mut self.mouth;
        let Some((at, text)) = m.queue.pop_front() else {
            m.now = None;
            if m.whole {
                let was = m.on;
                m.hush();
                if was {
                    self.said(cx);
                }
            }
            cx.notify();
            return;
        };
        m.run += 1;
        let run = m.run;
        m.now = Some((at, text.len()));
        m.lit = m.answer.then_some((at.0, at.1 + if m.words { 0 } else { text.len() }));
        let likes = super::likes::get(cx);
        let (tx, mut rx) = unbounded::<Said>();
        if self.hands.mute(&text) {
            pretend(text, tx, cx);
        } else {
            let how = How { voice: likes.voice, lang: folio_i18n::lang().code().to_string(), speed: likes.speed };
            let end = tx.clone();
            if self.mouth.speaker.say(&text, &how, move |s| drop(tx.unbounded_send(s))).is_err() {
                // No voice: it is read, and it goes on as if it had been said.
                drop(end);
                self.mouth.hush();
                return self.said(cx);
            }
        }
        self.mouth._hear = Some(cx.spawn(async move |this, cx| {
            while let Some(s) = rx.next().await {
                let go = this.update(cx, |this, cx| {
                    if this.mouth.run != run {
                        return false;
                    }
                    match s {
                        Said::Word(r) => this.word(r, cx),
                        Said::End => {
                            // (not from inside the task that it replaces)
                            cx.spawn(async move |this, cx| {
                                this.update(cx, |this, cx| {
                                    if this.mouth.run == run {
                                        this.say_next(cx)
                                    }
                                })
                                .ok();
                            })
                            .detach();
                            return false;
                        }
                    }
                    true
                });
                if !go.unwrap_or(false) {
                    break;
                }
            }
        }));
        cx.notify();
    }

    fn word(&mut self, r: Range<usize>, cx: &mut Context<Self>) {
        self.mouth.words = true;
        if let (true, Some((at, len))) = (self.mouth.answer, self.mouth.now) {
            self.mouth.lit = Some((at.0, at.1 + r.end.min(len)));
            cx.notify();
        }
    }
}

/// As a voice would, without a sound (tests).
fn pretend(text: String, tx: UnboundedSender<Said>, cx: &mut Context<Pill>) {
    cx.spawn(async move |_, cx| {
        let mut at = 0;
        for w in text.split_inclusive(char::is_whitespace) {
            cx.background_executor().timer(Duration::from_millis(160)).await;
            tx.unbounded_send(Said::Word(at..at + w.trim_end().len())).ok();
            at += w.len();
        }
        tx.unbounded_send(Said::End).ok();
    })
    .detach();
}

pub fn speeds() -> [(Speed, String); 3] {
    use folio_i18n::tr;
    [(Speed::Slow, tr!("assist-pace-slow")), (Speed::Normal, tr!("assist-pace-normal")), (Speed::Fast, tr!("assist-pace-fast"))]
}

/// Whether a paragraph is a title (its figure is painted big).
pub fn is_heading(p: &Para) -> bool {
    p.kind == ParaKind::Heading
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_begins_to_speak_before_the_answer_ends() {
        let all = "Tienes dos cosas hoy: la reunión [1]. A las 10.30 sales, y luego";
        let p = answer_text::parse(all);
        let (said, next) = pieces(&p, (0, 0), false);
        let words: Vec<&str> = said.iter().map(|(_, s)| s.trim()).collect();
        assert_eq!(words, ["Tienes dos cosas hoy:", "la reunión    ."]);
        // The rest, once it ends, and nothing twice.
        let p = answer_text::parse(&format!("{all} nada más.\n- Otra"));
        let (said, next) = pieces(&p, next, true);
        let words: Vec<&str> = said.iter().map(|(_, s)| s.trim()).collect();
        assert_eq!(words, ["A las 10.30 sales, y luego nada más.", "Otra"]);
        assert!(pieces(&p, next, true).0.is_empty());
        assert_eq!(said[0].0.0, 0);
        assert_eq!(said[1].0, (1, 0));
    }
}
