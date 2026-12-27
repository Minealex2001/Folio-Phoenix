//! Notices to a channel through an address the channel gives (a webhook). Only the title of a task or a page goes,
//! never what is written in it.
//!
//! - Slack: <https://docs.slack.dev/messaging/sending-messages-using-incoming-webhooks/>
//! - Teams, with Workflows (the old connectors are gone since May 2026):
//!   <https://learn.microsoft.com/en-us/microsoftteams/platform/webhooks-and-connectors/how-to/add-incoming-webhook>
//! - Discord: <https://docs.discord.com/developers/resources/webhook>

use std::collections::BTreeMap;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::http::Http;
use crate::{Error, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Channel {
    Slack,
    Teams,
    Discord,
}

impl Channel {
    pub const ALL: [Channel; 3] = [Channel::Slack, Channel::Teams, Channel::Discord];

    pub fn id(self) -> &'static str {
        match self {
            Channel::Slack => "slack",
            Channel::Teams => "teams",
            Channel::Discord => "discord",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.id() == s)
    }

    pub fn name(self) -> &'static str {
        match self {
            Channel::Slack => "Slack",
            Channel::Teams => "Microsoft Teams",
            Channel::Discord => "Discord",
        }
    }

    /// The address somebody pasted, when it can be one of this channel's. Teams changes its hosts: any `https`.
    pub fn address(self, text: &str) -> Result<String> {
        let u = url::Url::parse(text.trim()).map_err(|_| Error::Address)?;
        let host = u.host_str().unwrap_or("");
        let good = match self {
            Channel::Slack => host.starts_with("hooks.slack") && host.ends_with(".com") && u.path().starts_with("/services/"),
            Channel::Discord => (host == "discord.com" || host.ends_with(".discord.com") || host == "discordapp.com") && u.path().starts_with("/api/") && u.path().contains("/webhooks/"),
            Channel::Teams => host.contains('.'),
        };
        // (debug: a server of one's own, to try it)
        let test = cfg!(debug_assertions) && host == "127.0.0.1";
        if good && u.scheme() == "https" || test { Ok(u.to_string()) } else { Err(Error::Address) }
    }

    /// The message in the shape each one takes. `link`: `(address, text)`.
    fn body(self, text: &str, link: Option<(&str, &str)>) -> Value {
        match self {
            Channel::Slack => {
                let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
                let l = link.map(|(u, t)| format!("\n<{}|{}>", esc(u), esc(t).replace('|', "/"))).unwrap_or_default();
                json!({"text": format!("{}{l}", esc(text))})
            }
            Channel::Discord => {
                let l = link.map(|(u, _)| format!("\n<{u}>")).unwrap_or_default();
                // 2,000 characters at most, and nobody is called by a title that has an `@`.
                let room = 2000 - l.chars().count().min(500);
                json!({"content": format!("{}{l}", plain(text).chars().take(room).collect::<String>()), "allowed_mentions": {"parse": []}})
            }
            Channel::Teams => {
                let mut card = json!({"$schema": "http://adaptivecards.io/schemas/adaptive-card.json", "type": "AdaptiveCard", "version": "1.2", "body": [{"type": "TextBlock", "text": plain(text), "wrap": true}]});
                if let Some((u, t)) = link {
                    card["actions"] = json!([{"type": "Action.OpenUrl", "title": t, "url": u}]);
                }
                json!({"type": "message", "attachments": [{"contentType": "application/vnd.microsoft.card.adaptive", "contentUrl": null, "content": card}]})
            }
        }
    }

    pub fn send(self, address: &str, text: &str, link: Option<(&str, &str)>) -> Result<()> {
        let text: String = text.chars().take(1500).collect();
        // (an answer that is not JSON, Slack's «ok», is a good one)
        match Http::new(self.id(), address, Vec::new()).send("POST", "", &[], Some(&self.body(&text, link))) {
            Ok(_) | Err(Error::Odd(_)) => Ok(()),
            Err(e) => Err(e),
        }
    }
}

/// Teams and Discord read Markdown: a title is only a title.
fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '*' | '_' | '`' | '~' | '[' | ']' | '\\' | '|' | '#') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Event {
    Due,
    New,
    Done,
    Comment,
    Trouble,
}

impl Event {
    pub const ALL: [Event; 5] = [Event::Due, Event::New, Event::Done, Event::Comment, Event::Trouble];

    pub fn id(self) -> &'static str {
        match self {
            Event::Due => "due",
            Event::New => "new",
            Event::Done => "done",
            Event::Comment => "comment",
            Event::Trouble => "trouble",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.id() == s)
    }
}

/// A task as far as a notice goes.
#[derive(Clone, Debug)]
pub struct Task {
    pub id: String,
    pub page: String,
    pub title: String,
    pub done: bool,
    /// It is due by now.
    pub late: bool,
}

/// The tasks the last time they were looked at. It is kept in a file, so what the phone does while the computer is
/// off is told when it is on again: only marks, no title nor id.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Watch(BTreeMap<String, u8>);

const DONE: u8 = 1;
const TOLD: u8 = 2;

impl Watch {
    pub fn read(text: &str) -> Option<Self> {
        let v: Value = serde_json::from_str(text).ok()?;
        Some(Self(v.as_object()?.iter().filter_map(|(k, v)| Some((k.clone(), v.as_u64()? as u8))).collect()))
    }

    pub fn write(&self) -> String {
        json!(self.0).to_string()
    }

    /// What happened since. The first time there is nothing to compare with: nothing did.
    pub fn look(&mut self, tasks: &[Task], first: bool) -> Vec<(Event, usize)> {
        let mut now = BTreeMap::new();
        let mut out = Vec::new();
        for (n, t) in tasks.iter().enumerate() {
            let key: String = Sha256::digest(format!("{}\n{}", t.page, t.id).as_bytes())[..9].iter().map(|b| format!("{b:02x}")).collect();
            let was = self.0.get(&key).copied();
            // (a task without a title is one being written: it will be new when it has one)
            if was.is_none() && t.title.trim().is_empty() {
                continue;
            }
            let mut is = if t.done { DONE } else { 0 };
            if t.late && !t.done {
                is |= TOLD;
            }
            if !first {
                match was {
                    None if !t.done => out.push((Event::New, n)),
                    Some(w) if w & DONE == 0 && t.done => out.push((Event::Done, n)),
                    _ => {}
                }
                if is & TOLD != 0 && was.unwrap_or(0) & TOLD == 0 {
                    out.push((Event::Due, n));
                }
            }
            now.insert(key, is);
        }
        self.0 = now;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_the_channels_own() {
        assert!(Channel::Slack.address(" https://hooks.slack.com/services/T0/B0/x ").is_ok());
        assert!(Channel::Discord.address("https://discord.com/api/webhooks/1/x").is_ok());
        assert!(Channel::Teams.address("https://prod-1.westeurope.logic.azure.com:443/workflows/x").is_ok());
        for (c, u) in [(Channel::Slack, "https://evil.com/services/T0"), (Channel::Slack, "http://hooks.slack.com/services/T0"), (Channel::Discord, "https://discord.com/channels/1"), (Channel::Teams, "nada")] {
            assert_eq!(c.address(u), Err(Error::Address), "{u}");
        }
    }

    #[test]
    fn a_title_cannot_be_more_than_a_title() {
        assert_eq!(Channel::Slack.body("<!channel> & co", Some(("folio://open/x", "Abrir")))["text"], "&lt;!channel&gt; &amp; co\n<folio://open/x|Abrir>");
        let d = Channel::Discord.body("@everyone **ya**", None);
        assert_eq!((d["content"].as_str(), d["allowed_mentions"]["parse"].as_array().map(Vec::len)), (Some("@everyone \\*\\*ya\\*\\*"), Some(0)));
        assert!(Channel::Discord.body(&"a".repeat(5000), Some(("https://x.y", ""))) ["content"].as_str().unwrap().chars().count() <= 2000);
        assert_eq!(Channel::Teams.body("[x](y)", None)["attachments"][0]["content"]["body"][0]["text"], "\\[x\\](y)");
    }

    #[test]
    fn what_happened_is_told_once() {
        let t = |id: &str, title: &str, done, late| Task { id: id.into(), page: "p".into(), title: title.into(), done, late };
        let mut w = Watch::default();
        assert!(w.look(&[t("a", "A", false, false), t("b", "B", false, true)], true).is_empty());
        let mut w = Watch::read(&w.write()).unwrap();
        let now = [t("a", "A", true, false), t("b", "B", false, true), t("c", "C", false, false), t("d", "", false, false)];
        assert_eq!(w.look(&now, false), [(Event::Done, 0), (Event::New, 2)]);
        assert!(w.look(&now, false).is_empty());
        assert_eq!(w.look(&[t("c", "C", false, true), t("d", "D", false, false)], false), [(Event::Due, 0), (Event::New, 1)]);
    }
}
