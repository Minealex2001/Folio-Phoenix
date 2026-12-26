//! What the people of a shared notebook say to each other, as in the desktop (`crates/app/src/cloud/talk.rs`; mockup
//! `crates/ui/mockup/conectar/`): the comments of a page and the chat. What is kept and how it travels, in `folio_store::talk`.

use std::collections::HashMap;

use folio_i18n::tr;
use folio_store::{About, Store};

use super::page::plain;

use super::*;

/// Messages of the chat that are shown.
const CHAT_MAX: usize = 300;
/// The names of who was ever in the notebook: the same place as the desktop's, that no other device sees.
const KV_NAMES: &str = "local.people";

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Spoken {
    pub id: String,
    /// Empty: this person.
    pub who: String,
    /// Which of the colours of people.
    pub color: u32,
    pub text: String,
    pub at_ms: i64,
    pub edited: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Remark {
    pub first: Spoken,
    /// Empty: about the page itself.
    pub block: String,
    pub quote: String,
    pub answers: Vec<Spoken>,
    pub done: bool,
}

/// What is said in the open notebook.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Talk {
    /// There is somebody to talk to, or something was said.
    pub can: bool,
    /// Of the page asked for.
    pub remarks: Vec<Remark>,
    pub chat: Vec<Spoken>,
    /// Not read: of the chat, of this page and of the others.
    pub new_chat: u32,
    pub new_here: u32,
    pub new_elsewhere: u32,
    /// The last thing another person said and nobody read here: when, and how to tell it.
    pub news_ms: i64,
    pub news: Option<String>,
}

fn names(s: &Store) -> HashMap<String, String> {
    s.kv_get(KV_NAMES).ok().flatten().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// The accounts and their names, in the order of their colours.
type People = Vec<(String, String)>;

fn said(m: folio_store::Said, me: &str, now: &People, known: &HashMap<String, String>) -> Spoken {
    let who = match now.iter().find(|(a, _)| *a == m.member) {
        _ if m.member == me => String::new(),
        Some((_, n)) => n.clone(),
        None => known.get(&m.member).cloned().unwrap_or_else(|| tr!("cloud-share-somebody")),
    };
    Spoken { color: now.iter().position(|(a, _)| *a == m.member).unwrap_or(0) as u32, id: m.id, who, text: m.text, at_ms: m.at, edited: m.edited }
}

fn read(s: &Store, page: Option<&str>, now: &People) -> Res<Talk> {
    let (me, known) = (s.actor().member, names(s));
    let one = |m| said(m, &me, now, &known);
    let remarks: Vec<Remark> = page
        .map(|p| s.talk_threads(p))
        .transpose()?
        .unwrap_or_default()
        .into_iter()
        .map(|t| Remark { first: one(t.first), block: t.block, quote: t.quote, answers: t.answers.into_iter().map(one).collect(), done: t.done })
        .collect();
    let chat: Vec<Spoken> = s.talk_chat(CHAT_MAX)?.into_iter().map(one).collect();
    let (unread, last) = (s.talk_unread()?, s.talk_last_of_others()?);
    let here = page.and_then(|p| unread.pages.get(p)).copied().unwrap_or(0);
    let elsewhere = unread.pages.values().sum::<usize>() - here;
    Ok(Talk {
        can: now.len() > 1 || !chat.is_empty() || !remarks.is_empty() || last.is_some(),
        remarks,
        chat,
        new_chat: unread.chat as u32,
        new_here: here as u32,
        new_elsewhere: elsewhere as u32,
        news_ms: last.as_ref().map_or(0, |(m, _)| m.at),
        news: last.filter(|_| unread.chat + here + elsewhere > 0).map(|(m, page)| {
            let who = one(m).who;
            if page.is_none() { tr!("cloud-talk-new-chat", who = who.as_str()) } else { tr!("cloud-talk-new-comment", who = who.as_str()) }
        }),
    })
}

impl Notebook {
    /// Whoever is in it, in the order of their colours; and their names are kept, for when there is no connection.
    fn people(&self) -> People {
        let Some(f) = self.folio() else { return Vec::new() };
        let p = lock(&f.sharing.people);
        if p.0.is_none() || p.0 != self.cloud() { Vec::new() } else { p.1.iter().map(|(a, n)| (a.to_string(), n.clone())).collect() }
    }
}

#[uniffi::export]
impl Notebook {
    /// What is said in the notebook, and in `page` if one is open.
    pub fn talk(&self, page: Option<String>) -> Result<Talk> {
        let now = self.people();
        self.here(|s| {
            let mut known = names(s);
            if now.iter().any(|(a, n)| known.get(a) != Some(n)) {
                known.extend(now.iter().cloned());
                s.kv_set(KV_NAMES, &serde_json::to_vec(&known)?)?;
            }
            read(s, page.as_deref(), &now)
        })
    }

    pub fn say_in_chat(&self, text: String) -> Result<()> {
        self.write(|s| s.talk_say(About::Chat, &text).map(drop))
    }

    /// About `quote` in `block` (as it is written, with its marks), or about the page itself with both empty.
    pub fn comment(&self, page: String, block: String, quote: String, text: String) -> Result<()> {
        let quote = plain(&quote);
        self.write(|s| s.talk_say(About::Page { page, block, quote }, &text).map(drop))
    }

    pub fn answer_comment(&self, comment: String, text: String) -> Result<()> {
        self.write(|s| {
            s.talk_say(About::Answer { to: comment.clone() }, &text)?;
            // Something else to say of what was resolved: it is open again.
            if s.talk_is_settled(&comment)? { s.talk_settle(&comment, false) } else { Ok(()) }
        })
    }

    pub fn change_said(&self, id: String, text: String) -> Result<()> {
        self.write(|s| s.talk_edit(&id, &text).map(drop))
    }

    /// What it was, for `put_back_said`.
    pub fn delete_said(&self, id: String) -> Result<Option<String>> {
        self.write(|s| s.talk_delete(&id))
    }

    pub fn put_back_said(&self, id: String, was: String) -> Result<()> {
        self.write(|s| s.talk_put_back(&id, &was))
    }

    pub fn settle_comment(&self, id: String, done: bool) -> Result<()> {
        self.write(|s| s.talk_settle(&id, done))
    }

    /// The comments of `page`, or the chat, have been seen.
    pub fn talk_seen(&self, page: Option<String>) -> Result<()> {
        self.here(|s| s.talk_mark_read(page.as_deref()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_said_has_its_name_and_its_colour() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Store::create(&d.path().join("n.db"), notebook::opts("folio-phone")).unwrap();
        s.sync_apply_roster("ana", &[folio_store::RosterEntry { member: "ana".into(), role: folio_store::Role::Owner }]).unwrap();
        let page = s.create_page(None, "Viaje").unwrap().id;
        s.talk_say(About::Chat, "Hola").unwrap();
        s.talk_say(About::Page { page: page.clone(), block: "b".into(), quote: "El tren".into() }, "¿A qué hora?").unwrap();
        let me = s.actor().member;
        let t = read(&s, Some(&page), &vec![("otra".into(), "marta".into()), (me, "ana".into())]).unwrap();
        assert!(t.can && t.news.is_none() && t.new_chat == 0);
        assert_eq!((t.chat[0].who.as_str(), t.chat[0].color), ("", 1));
        assert_eq!((t.remarks[0].quote.as_str(), t.remarks[0].done), ("El tren", false));
        assert!(read(&s, None, &Vec::new()).unwrap().remarks.is_empty());
    }
}
