//! «En cualquier aplicación» (Ajustes › Atajos): shortcuts that work while another application is in front. Off until
//! somebody turns them on, and of this computer only. Windows, macOS and X11 through `global-hotkey`; under Wayland no
//! application may read the keys, so the desktop is asked for them (the GlobalShortcuts portal) and has the last word.

use std::collections::BTreeMap;

use folio_i18n::tr;
use gpui::App;
use serde_json::{Value, json};

use crate::tray::Cmd;

/// One of them, as it is kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    pub on: bool,
    /// As in [`crate::keymap`].
    pub keys: String,
}

pub type Keys = BTreeMap<String, Key>;

/// Id and default keys (none: to be added), in the order they are shown.
pub const ALL: [(&str, &str); 5] = [("show", "ctrl-alt-f"), ("task", "ctrl-alt-t"), ("search", ""), ("meeting", ""), ("quill", "ctrl-alt-space")];

pub fn label(id: &str) -> String {
    match id {
        "show" => tr!("keys-global-show"),
        "task" => tr!("keys-task"),
        "search" => tr!("keys-search"),
        "quill" => tr!("assist-pc-keys-global"),
        _ => tr!("keys-global-meeting"),
    }
}

fn command(id: &str) -> Option<Cmd> {
    Some(match id {
        "show" => Cmd::Toggle,
        "task" => Cmd::QuickTask,
        "search" => Cmd::Search,
        "meeting" => Cmd::ToggleMeeting,
        "quill" => Cmd::Quill,
        _ => return None,
    })
}

/// The one kept, or its default, off.
pub fn of(keys: &Keys, id: &str) -> Key {
    keys.get(id).filter(|k| crate::keymap::parse(&k.keys).is_some()).cloned().unwrap_or_else(|| {
        let keys = ALL.iter().find(|(i, _)| *i == id).map_or("", |(_, k)| k);
        // (written as it is kept: `mod` is Ctrl where there is no ⌘)
        Key { on: false, keys: crate::keymap::parse(keys).map(|k| crate::keymap::canonical(&k)).unwrap_or_default() }
    })
}

pub fn to_json(keys: &Keys) -> Value {
    keys.iter().map(|(id, k)| (id.clone(), json!({ "on": k.on, "keys": k.keys }))).collect::<serde_json::Map<_, _>>().into()
}

pub fn from_json(v: Option<&Value>) -> Keys {
    let Some(Value::Object(m)) = v else { return Keys::new() };
    m.iter()
        .filter_map(|(id, k)| Some((id.clone(), Key { on: k["on"].as_bool()?, keys: k["keys"].as_str()?.to_string() })))
        .collect()
}

/// Whether there is any other application to be in front of.
pub fn available() -> bool {
    cfg!(not(target_arch = "wasm32"))
}

/// Ask the system for the ones that are on, and leave the others.
pub fn set(keys: &Keys, cx: &mut App) {
    #[cfg(not(target_arch = "wasm32"))]
    imp::set(keys, cx);
    #[cfg(target_arch = "wasm32")]
    let _ = (keys, cx);
}

/// While new keys are being typed, those of now do nothing. (Under Wayland the desktop would ask again.)
pub fn pause(cx: &mut App) {
    if !wayland(cx) {
        set(&Keys::new(), cx);
    }
}

fn wayland(cx: &App) -> bool {
    cfg!(target_os = "linux") && cx.compositor_name() == "Wayland"
}

/// Whether `k` may be the keys of `id`.
pub fn check(keys: &Keys, id: &str, k: &gpui::Keystroke) -> Result<(), crate::keymap::Refused> {
    use crate::keymap::Refused;
    let m = &k.modifiers;
    if !(m.control || m.alt || m.platform) {
        return Err(Refused::Plain);
    }
    crate::keymap::check("", k)?;
    let c = crate::keymap::canonical(k);
    match ALL.iter().find(|(i, _)| *i != id && of(keys, i).keys == c) {
        Some((i, _)) => Err(Refused::Used(label(i))),
        None => Ok(()),
    }
}

/// What the system said of one: `Err` with why it does not work, `Ok(Some(_))` with the keys the desktop gave it instead.
pub fn status(id: &str) -> Result<Option<String>, String> {
    #[cfg(not(target_arch = "wasm32"))]
    return imp::status(id);
    #[cfg(target_arch = "wasm32")]
    {
        let _ = id;
        Ok(None)
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use futures::StreamExt;
    use futures::channel::mpsc::{UnboundedSender, unbounded};
    use global_hotkey::hotkey::HotKey;
    use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
    use gpui::{App, Task};

    use super::*;

    #[derive(Default)]
    struct State {
        /// What was asked for.
        now: Vec<(&'static str, String)>,
        manager: Option<GlobalHotKeyManager>,
        held: Vec<HotKey>,
        status: HashMap<&'static str, Result<Option<String>, String>>,
        pressed: Option<UnboundedSender<Pressed>>,
        /// The conversation with the desktop: over when it is dropped.
        #[cfg(target_os = "linux")]
        portal: Option<Task<()>>,
        _loop: Option<Task<()>>,
    }

    enum Pressed {
        Key(u32),
        #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
        Id(String),
    }

    thread_local! {
        // (the manager belongs to the thread of the interface on Windows and macOS)
        static STATE: RefCell<State> = RefCell::default();
    }

    pub fn status(id: &str) -> Result<Option<String>, String> {
        STATE.with_borrow(|s| s.status.get(id).cloned().unwrap_or(Ok(None)))
    }

    /// `ctrl+alt+f`, as `global-hotkey` reads it.
    pub(super) fn hotkey(keys: &str) -> Option<HotKey> {
        let k = crate::keymap::parse(keys)?;
        let m = &k.modifiers;
        let mut out = String::new();
        for (on, name) in [(m.control, "ctrl+"), (m.alt, "alt+"), (m.shift, "shift+"), (m.platform, "super+")] {
            if on {
                out.push_str(name);
            }
        }
        (out + &k.key).parse().ok()
    }

    pub fn set(keys: &Keys, cx: &mut App) {
        let want: Vec<(&'static str, String)> = ALL.iter().map(|(id, _)| (*id, of(keys, id))).filter(|(_, k)| k.on).map(|(id, k)| (id, k.keys)).collect();
        if STATE.with_borrow(|s| s.now == want) {
            return;
        }
        if STATE.with_borrow(|s| s.pressed.is_none()) {
            listen(cx);
        }
        STATE.with_borrow_mut(|s| {
            s.now.clone_from(&want);
            s.status.clear();
            if let Some(m) = &s.manager {
                for k in s.held.drain(..) {
                    m.unregister(k).ok();
                }
            }
        });
        #[cfg(target_os = "linux")]
        {
            STATE.with_borrow_mut(|s| s.portal = None);
            if wayland(cx) {
                if !want.is_empty() {
                    let task = cx.spawn(async move |cx| {
                        if let Err(e) = portal(want.clone(), cx).await {
                            crate::diag::warn("global keys: the desktop has no shortcuts for applications", &[("error", crate::diag::err(&e))]);
                            STATE.with_borrow_mut(|s| want.iter().for_each(|(id, _)| drop(s.status.insert(id, Err(tr!("keys-err-desktop"))))));
                            cx.update(|cx| cx.refresh_windows());
                        }
                    });
                    STATE.with_borrow_mut(|s| s.portal = Some(task));
                }
                return;
            }
        }
        STATE.with_borrow_mut(|s| {
            if want.is_empty() {
                s.manager = None;
                return;
            }
            if s.manager.is_none() {
                match GlobalHotKeyManager::new() {
                    Ok(m) => s.manager = Some(m),
                    Err(e) => crate::diag::warn("global keys: not available", &[("error", crate::diag::err(&e))]),
                }
            }
            for (id, keys) in &want {
                let done = match (&s.manager, hotkey(keys)) {
                    (Some(m), Some(k)) => m.register(k).map(|()| k).map_err(|e| {
                        crate::diag::info("global keys: refused", &[("id", (*id).into()), ("error", crate::diag::err(&e))]);
                        tr!("keys-err-other-app")
                    }),
                    _ => Err(tr!("keys-err-cannot")),
                };
                match done {
                    Ok(k) => s.held.push(k),
                    Err(why) => drop(s.status.insert(id, Err(why))),
                }
            }
        });
    }

    /// Carry out what is pressed, on the thread of the interface.
    fn listen(cx: &mut App) {
        let (tx, mut rx) = unbounded();
        let sender = tx.clone();
        GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
            if e.state() == HotKeyState::Pressed {
                sender.unbounded_send(Pressed::Key(e.id())).ok();
            }
        }));
        let task = cx.spawn(async move |cx| {
            while let Some(p) = rx.next().await {
                let id = match p {
                    Pressed::Id(id) => Some(id),
                    Pressed::Key(n) => STATE.with_borrow(|s| s.now.iter().find(|(_, k)| hotkey(k).is_some_and(|k| k.id() == n)).map(|(id, _)| id.to_string())),
                };
                if let Some(c) = id.as_deref().and_then(command) {
                    cx.update(|cx| crate::shell::run(c, cx));
                }
            }
        });
        STATE.with_borrow_mut(|s| {
            s.pressed = Some(tx);
            s._loop = Some(task);
        });
    }

    /// The desktop's way under Wayland (xdg-desktop-portal, `org.freedesktop.portal.GlobalShortcuts`): it shows the person
    /// what is asked for and tells when it is pressed. The session, and with it the keys, ends with this future.
    #[cfg(target_os = "linux")]
    async fn portal(want: Vec<(&'static str, String)>, cx: &mut gpui::AsyncApp) -> anyhow::Result<()> {
        use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
        if let Ok(id) = "folio".parse() {
            ashpd::register_host_app(id).await.ok();
        }
        let p = GlobalShortcuts::new().await?;
        let session = p.create_session(Default::default()).await?;
        let list: Vec<NewShortcut> = want.iter().map(|(id, k)| NewShortcut::new(*id, label(id)).preferred_trigger(trigger(k).as_deref())).collect();
        let mut pressed = p.receive_activated().await?;
        let given = p.bind_shortcuts(&session, &list, None, Default::default()).await?.response()?;
        STATE.with_borrow_mut(|s| {
            for (id, _) in &want {
                let got = given.shortcuts().iter().find(|g| g.id() == *id).map(|g| g.trigger_description().to_string());
                s.status.insert(id, got.map(|g| Some(g).filter(|g| !g.is_empty())).ok_or_else(|| tr!("keys-err-desktop")));
            }
        });
        cx.update(|cx| cx.refresh_windows());
        while let Some(a) = pressed.next().await {
            if let Some(tx) = STATE.with_borrow(|s| s.pressed.clone()) {
                tx.unbounded_send(Pressed::Id(a.shortcut_id().to_string())).ok();
            }
        }
        Ok(())
    }

    /// `CTRL+ALT+f`: the shortcuts specification of freedesktop.org, with the names of xkbcommon.
    #[cfg(target_os = "linux")]
    pub(super) fn trigger(keys: &str) -> Option<String> {
        let k = crate::keymap::parse(keys)?;
        let m = &k.modifiers;
        let mut out = String::new();
        for (on, name) in [(m.control, "CTRL+"), (m.alt, "ALT+"), (m.shift, "SHIFT+"), (m.platform, "LOGO+")] {
            if on {
                out.push_str(name);
            }
        }
        out.push_str(&match k.key.as_str() {
            "space" => "space".to_string(),
            "enter" => "Return".into(),
            "tab" => "Tab".into(),
            "escape" => "Escape".into(),
            "," => "comma".into(),
            "." => "period".into(),
            "-" => "minus".into(),
            f if f.len() > 1 && f.starts_with('f') => f.to_uppercase(),
            k if k.chars().count() == 1 => k.into(),
            _ => return None,
        });
        Some(out)
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn they_are_off_until_turned_on_and_read_back() {
        let mut keys = Keys::new();
        for (id, _) in ALL {
            let k = of(&keys, id);
            assert!(!k.on && (k.keys.is_empty() || imp::hotkey(&k.keys).is_some()) && command(id).is_some(), "{id}");
            assert!(!label(id).contains("keys-"));
        }
        keys.insert("show".into(), Key { on: true, keys: "mod-alt-g".into() });
        assert_eq!(from_json(Some(&to_json(&keys))), keys);
        assert!(of(&keys, "show").on);
        assert!(from_json(Some(&json!({"show": 3}))).is_empty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn as_the_desktop_reads_them() {
        assert_eq!(imp::trigger("ctrl-alt-f").as_deref(), Some("CTRL+ALT+f"));
        assert_eq!(imp::trigger("ctrl-shift-f9").as_deref(), Some("CTRL+SHIFT+F9"));
    }
}
