//! The shortcuts a person can change (Ajustes › Atajos): what each is by default, what it is now, and the bindings made
//! from that. The rest of the keys (arrows, copy, undo…) belong to their own modules.
//!
//! They are kept as gpui writes them, with `mod` for the key of commands (Ctrl, ⌘ on a Mac), so the same setting is
//! good on every system: `mod-shift-t`.

use std::collections::BTreeMap;
use std::sync::RwLock;

use folio_i18n::tr;
use gpui::{App, KeyBinding, Keystroke};

use crate::app::ROOT_CONTEXT;

pub type Keys = BTreeMap<String, String>;

pub struct Command {
    pub id: &'static str,
    label: fn() -> String,
    keys: fn() -> &'static str,
    bind: fn(&'static str) -> Vec<KeyBinding>,
}

macro_rules! cmd {
    ($id:literal, $label:literal, $keys:expr, $($action:expr => $ctx:expr),+) => {
        Command { id: $id, label: || tr!($label), keys: || $keys, bind: |k| vec![$(KeyBinding::new(k, $action, Some($ctx))),+] }
    };
}

/// In the order they are shown.
pub static COMMANDS: &[Command] = &[
    cmd!("search", "keys-search", "mod-k", crate::app::OpenSearch => ROOT_CONTEXT),
    cmd!("new-page", "keys-new-page", "mod-n", crate::app::NewPage => ROOT_CONTEXT),
    cmd!("task", "keys-task", "mod-shift-t", crate::capture::QuickTask => ROOT_CONTEXT),
    cmd!("quill", "keys-quill", "mod-j", crate::app::ToggleQuill => ROOT_CONTEXT, crate::page_quill::QuillInline => "FolioPage"),
    cmd!("highlight", "keys-highlight", "mod-shift-h", crate::editor::ToggleHighlight => crate::editor::CONTEXT),
    cmd!("ink", "keys-ink", "mod-shift-l", crate::editor::ToggleInk => crate::editor::CONTEXT),
    cmd!("bold", "keys-bold", "mod-b", crate::editor::ToggleBold => crate::editor::CONTEXT),
    cmd!("italic", "keys-italic", "mod-i", crate::editor::ToggleItalic => crate::editor::CONTEXT),
    cmd!("code", "keys-code", "mod-e", crate::editor::ToggleCode => crate::editor::CONTEXT),
    cmd!("strike", "keys-strike", "mod-shift-s", crate::editor::ToggleStrike => crate::editor::CONTEXT),
    cmd!("duplicate", "keys-duplicate", "mod-d", crate::editor::DuplicateBlock => crate::editor::CONTEXT),
    cmd!("meeting-mark", "keys-meeting-mark", "mod-shift-b", crate::meetings_glue::AddMeetingBookmark => ROOT_CONTEXT),
    cmd!("zen", "keys-zen", "f11", crate::app::ToggleZen => ROOT_CONTEXT),
    cmd!("back", "keys-back", crate::nav_history::keys(crate::keys::mac()).0, crate::app::NavBack => ROOT_CONTEXT),
    cmd!("forward", "keys-forward", crate::nav_history::keys(crate::keys::mac()).1, crate::app::NavForward => ROOT_CONTEXT),
    cmd!("next-tab", "keys-next-tab", "ctrl-tab", crate::app::NextTab => ROOT_CONTEXT),
    cmd!("prev-tab", "keys-prev-tab", "ctrl-shift-tab", crate::app::PrevTab => ROOT_CONTEXT),
    cmd!("close-tab", "keys-close-tab", "mod-w", crate::app::CloseTab => ROOT_CONTEXT),
    cmd!("settings", "keys-settings", "mod-,", crate::lock::OpenSettings => ROOT_CONTEXT),
    cmd!("lock", "keys-lock", "mod-l", crate::lock::LockNow => ROOT_CONTEXT),
];

/// The ones changed, for the texts that name a shortcut (they have no `cx`).
static CHANGED: RwLock<Keys> = RwLock::new(Keys::new());

impl Command {
    pub fn label(&self) -> String {
        (self.label)()
    }

    /// What it is now, as it is kept.
    pub fn keys(&self) -> String {
        let changed = CHANGED.read().unwrap_or_else(|e| e.into_inner()).get(self.id).filter(|k| parse(k).is_some()).cloned();
        changed.unwrap_or_else(|| self.default_keys())
    }

    fn default_keys(&self) -> String {
        canonical(&parse((self.keys)()).expect("a default is a key"))
    }

    pub fn is_changed(&self) -> bool {
        self.keys() != self.default_keys()
    }
}

/// As gpui reads it here. (A binding wants it to live for ever: each one is kept once.)
fn native(keys: &str) -> &'static str {
    let with = if crate::keys::mac() { "cmd-" } else { "ctrl-" };
    crate::wording::intern(&keys.strip_prefix("mod-").map_or_else(|| keys.to_string(), |rest| format!("{with}{rest}")))
}

pub fn parse(keys: &str) -> Option<Keystroke> {
    Keystroke::parse(native(keys)).ok().filter(|k| !k.key.is_empty())
}

/// How a keystroke is kept.
pub fn canonical(k: &Keystroke) -> String {
    let (m, mac) = (&k.modifiers, crate::keys::mac());
    let mut out = String::new();
    if if mac { m.platform } else { m.control } {
        out.push_str("mod-");
    }
    if mac && m.control {
        out.push_str("ctrl-");
    }
    if m.alt {
        out.push_str("alt-");
    }
    if m.shift {
        out.push_str("shift-");
    }
    out + &k.key
}

/// Why these keys cannot be a shortcut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// On its own it writes a letter.
    Plain,
    /// Folio or the system need it (copy, undo…).
    Taken,
    /// Another command's.
    Used(String),
}

impl Refused {
    pub fn text(&self) -> String {
        match self {
            Refused::Plain => tr!("keys-err-plain", key = crate::wording::shortcut("Mod")),
            Refused::Taken => tr!("keys-err-taken"),
            Refused::Used(who) => tr!("keys-err-used", name = who.as_str()),
        }
    }
}

fn is_f_key(key: &str) -> bool {
    key.strip_prefix('f').is_some_and(|n| n.parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)))
}

/// Keys that are not for changing.
fn reserved(k: &Keystroke) -> bool {
    let c = canonical(k);
    matches!(
        c.as_str(),
        "mod-c" | "mod-v" | "mod-x" | "mod-z" | "mod-y" | "mod-shift-z" | "mod-a" | "mod-p" | "mod-f" | "mod-q" | "mod-0" | "mod-+" | "mod-=" | "mod--" | "mod-enter" | "f10" | "shift-f10" | "shift-f11" | "alt-f4"
    ) || (crate::keys::mac() && matches!(c.as_str(), "mod-h" | "mod-m" | "mod-space" | "mod-tab"))
        || matches!(k.key.as_str(), "backspace" | "delete" | "home" | "end" | "escape" | "enter" | "+")
        || (k.key == "tab" && !COMMANDS.iter().any(|x| x.default_keys() == c))
        // The arrows, but for those that are of a shortcut already.
        || (matches!(k.key.as_str(), "up" | "down" | "left" | "right") && !COMMANDS.iter().any(|x| x.default_keys() == c))
}

/// Whether `k` may be the keys of command `id`.
pub fn check(id: &str, k: &Keystroke) -> Result<(), Refused> {
    let m = &k.modifiers;
    if !(m.control || m.alt || m.platform || is_f_key(&k.key)) {
        return Err(Refused::Plain);
    }
    if reserved(k) || (m.platform && !crate::keys::mac()) {
        return Err(Refused::Taken);
    }
    let keys = canonical(k);
    match COMMANDS.iter().find(|c| c.id != id && c.keys() == keys) {
        Some(c) => Err(Refused::Used(c.label())),
        None => Ok(()),
    }
}

/// `Ctrl+Mayús+T`, `⌘⇧T`.
pub fn shown(keys: &str) -> String {
    parse(keys).map(|k| crate::app_menu::keys_text(&k, crate::keys::mac())).unwrap_or_default()
}

/// The shortcut of a command, as it is shown.
pub fn text(id: &str) -> String {
    COMMANDS.iter().find(|c| c.id == id).map(|c| shown(&c.keys())).unwrap_or_default()
}

/// What a command's keys are now, as they are kept.
pub fn keys_of(id: &str) -> String {
    COMMANDS.iter().find(|c| c.id == id).map(Command::keys).unwrap_or_default()
}

/// Key by key, for the little boxes.
pub fn caps(keys: &str) -> Vec<&'static str> {
    parse(keys).map(|k| crate::wording::key_caps(&crate::app_menu::key_names(&k, crate::keys::mac()))).unwrap_or_default()
}

/// Every key of the app, the changed ones included.
pub fn bind_all(cx: &mut App) {
    cx.clear_key_bindings();
    // (first: the menus show the first one of each action)
    cx.bind_keys(COMMANDS.iter().flat_map(|c| (c.bind)(native(&c.keys()))));
    crate::editor::bind_keys(cx);
    crate::page::bind_keys(cx);
    crate::canvas_view::bind_keys(cx);
    crate::app::bind_keys(cx);
}

/// The settings say which are changed: bind them if they are others.
pub fn set(changed: &Keys, cx: &mut App) {
    {
        let mut now = CHANGED.write().unwrap_or_else(|e| e.into_inner());
        if *now == *changed {
            return;
        }
        now.clone_from(changed);
    }
    bind_all(cx);
    // (the menu bar of macOS says them too)
    crate::app_menu::rebuild(cx);
}

pub fn from_json(v: Option<&serde_json::Value>) -> Keys {
    let Some(serde_json::Value::Object(m)) = v else { return Keys::new() };
    m.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str().filter(|s| !s.is_empty())?.to_string()))).collect()
}

/// (only to tell apart the actions in a test)
#[cfg(test)]
fn action_of(c: &Command) -> Box<dyn gpui::Action> {
    (c.bind)(native(&c.default_keys()))[0].action().boxed_clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_all_different_and_read_back() {
        let mut seen = std::collections::HashSet::new();
        for c in COMMANDS {
            let k = c.default_keys();
            assert!(seen.insert(k.clone()), "{k} twice");
            assert_eq!(canonical(&parse(&k).unwrap()), k);
            assert!(!shown(&k).is_empty() && !c.label().contains("keys-"));
            assert!(!(c.bind)(native(&k)).is_empty());
            assert!(!action_of(c).name().is_empty());
            // Its own keys can be given back to it.
            assert_eq!(check(c.id, &parse(&k).unwrap()), Ok(()), "{k}");
        }
        assert_eq!(COMMANDS.iter().find(|c| c.id == "task").unwrap().default_keys(), "mod-shift-t");
    }

    #[test]
    fn what_cannot_be_a_shortcut() {
        let k = |s: &str| parse(s).unwrap();
        assert_eq!(check("zen", &k("a")), Err(Refused::Plain));
        assert_eq!(check("zen", &k("shift-a")), Err(Refused::Plain));
        assert_eq!(check("zen", &k("f9")), Ok(()));
        assert_eq!(check("zen", &k("mod-c")), Err(Refused::Taken));
        assert_eq!(check("zen", &k("alt-up")), Err(Refused::Taken));
        assert!(matches!(check("zen", &k("mod-n")), Err(Refused::Used(_))));
        assert_eq!(check("zen", &k("mod-alt-m")), Ok(()));
    }
}
