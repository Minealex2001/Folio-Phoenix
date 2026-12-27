//! Ajustes › Integraciones, «Música»: a card, and its page: the three steps of Spotify, its player for this computer,
//! the zen mode and the other applications.

use std::path::PathBuf;

use folio_i18n::tr;
use folio_music::soloist::{self as solo, End};
use folio_music::auth;
use folio_ui::forms::{SettingsGroup, SettingsRow, SettingsSection};
use folio_ui::motion::{Edge, slide_in};
use folio_ui::prelude::*;
use folio_ui::primitives::{Button, Switch};
use folio_ui::{Tokens, tokens};
use gpui::prelude::*;
use gpui::{AnyElement, App, ClickEvent, ClipboardItem, Context, Entity, FontWeight, PathPromptOptions, Subscription, WeakEntity, Window, div, px};
use web_time::Duration;

use super::{Account, Load, Music, MusicMenu};
use crate::app::{FolioApp, MenuKind};
use crate::cloud::prefs_sync::only_here;
use crate::field::{FieldEvent, TextField};

const DASHBOARD: &str = "https://developer.spotify.com/dashboard/create";

/// The next time the card is made or drawn, its page is open.
struct OpenNext(bool);
impl gpui::Global for OpenNext {}

pub(super) fn open_next(cx: &mut App) {
    cx.set_global(OpenNext(true));
}

/// Something that is being typed or waited for.
#[derive(Clone, PartialEq)]
enum Busy {
    No,
    /// The browser.
    Signing,
    Solo,
}

pub struct MusicCard {
    app: WeakEntity<FolioApp>,
    music: Entity<Music>,
    page: bool,
    step: usize,
    client: Entity<TextField>,
    key: Entity<TextField>,
    /// The key of Soloist is being asked.
    keying: bool,
    copied: bool,
    busy: Busy,
    error: Option<String>,
    leaving: bool,
    _subs: Vec<Subscription>,
}

impl MusicCard {
    pub fn make(cx: &mut App) -> Option<Entity<Self>> {
        let music = super::music(cx)?;
        Some(cx.new(|cx| Self::new(music, cx)))
    }

    fn new(music: Entity<Music>, cx: &mut Context<Self>) -> Self {
        let app = music.read(cx).app.clone();
        let client = cx.new(|cx| TextField::plain("mc-client", &tr!("music-client-hint"), cx).compact());
        let key = cx.new(|cx| TextField::secret("mc-key", &tr!("music-solo-key"), cx).compact());
        let subs = vec![
            cx.observe(&music, |_, _, cx| cx.notify()),
            cx.subscribe(&client, |this, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Submit => this.client_done(cx),
                FieldEvent::Changed => {
                    this.error = None;
                    cx.notify();
                }
                FieldEvent::Escape => {}
            }),
            cx.subscribe(&key, |this, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Submit => this.key_done(cx),
                FieldEvent::Changed => {
                    this.error = None;
                    cx.notify();
                }
                FieldEvent::Escape => {
                    this.keying = false;
                    cx.notify();
                }
            }),
        ];
        Self { app, music, page: false, step: 0, client, key, keying: false, copied: false, busy: Busy::No, error: None, leaving: false, _subs: subs }
    }

    pub fn in_page(&self, cx: &App) -> bool {
        self.page || cx.try_global::<OpenNext>().is_some_and(|o| o.0)
    }

    fn open_page(&mut self, cx: &mut Context<Self>) {
        cx.set_global(OpenNext(false));
        if !self.page {
            self.page = true;
            (self.step, self.error, self.leaving, self.keying) = (0, None, false, false);
            // Signed out: only the last step is left.
            if let Some(c) = self.music.read(cx).prefs.client.clone() {
                self.client.update(cx, |f, cx| f.set_value(&c, cx));
                self.step = 2;
            }
        }
        cx.notify();
    }

    fn close_page(&mut self, cx: &mut Context<Self>) {
        self.page = false;
        self.music.update(cx, |m, _| m.stop_signing());
        self.busy = Busy::No;
        cx.notify();
    }

    fn client_done(&mut self, cx: &mut Context<Self>) {
        if auth::client_id(&self.client.read(cx).value()).is_none() {
            self.error = Some(tr!("music-client-bad"));
            self.client.update(cx, |f, cx| f.fail(cx));
        } else {
            (self.step, self.error) = (2, None);
        }
        cx.notify();
    }

    fn sign_in(&mut self, cx: &mut Context<Self>) {
        let Some(client) = auth::client_id(&self.client.read(cx).value()) else {
            self.step = 1;
            return self.client_done(cx);
        };
        (self.busy, self.error) = (Busy::Signing, None);
        let me = cx.weak_entity();
        self.music.update(cx, |m, cx| {
            m.sign_in(
                &client,
                move |cx, r| {
                    me.update(cx, |this, cx| {
                        this.busy = Busy::No;
                        this.error = r.err().flatten();
                        cx.notify();
                    })
                    .ok();
                    // Folio had been left for the browser.
                    crate::shell::show_main(cx);
                },
                cx,
            );
        });
        cx.notify();
    }

    fn stop_signing(&mut self, cx: &mut Context<Self>) {
        self.music.update(cx, |m, _| m.stop_signing());
        self.busy = Busy::No;
        cx.notify();
    }

    fn choose_solo(&mut self, cx: &mut Context<Self>) {
        #[cfg(debug_assertions)]
        if let Some(p) = std::env::var_os("FOLIO_TEST_PICK_SOLOIST") {
            return self.install(p.into(), cx);
        }
        let rx = crate::picker::paths(cx, PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some(tr!("music-solo-choose").into()) });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let Some(p) = paths.into_iter().next() else { return };
            this.update(cx, |this, cx| this.install(p, cx)).ok();
        })
        .detach();
    }

    fn install(&mut self, from: PathBuf, cx: &mut Context<Self>) {
        (self.busy, self.error) = (Busy::Solo, None);
        let to = self.music.update(cx, |m, _| {
            // (a program that is running cannot be put in the place of itself)
            m.soloist = None;
            m.here = None;
            m.dir.join("soloist").join("app")
        });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_spawn(async move {
                    std::fs::create_dir_all(to.parent().unwrap_or(&to))?;
                    let exe = solo::install(&from, &to)?;
                    let v = solo::version(&exe).ok_or(std::io::ErrorKind::InvalidData)?;
                    Ok::<_, std::io::Error>((exe, v))
                })
                .await;
            this.update(cx, |this, cx| {
                this.busy = Busy::No;
                match r {
                    Ok((exe, version)) => {
                        let keyed = this.music.update(cx, |m, cx| {
                            m.ended = None;
                            m.change(|p| (p.soloist, p.version) = (Some(exe), version), cx);
                            m.open_soloist(cx);
                            m.prefs.keyed
                        });
                        this.keying = !keyed;
                    }
                    Err(e) => {
                        crate::diag::warn("music: Soloist not taken", &[("error", crate::diag::err(&e))]);
                        this.error = Some(tr!("music-solo-bad"));
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn key_done(&mut self, cx: &mut Context<Self>) {
        let key = zeroize::Zeroizing::new(self.key.read(cx).value().trim().to_string());
        let (exe, data) = {
            let m = self.music.read(cx);
            (m.prefs.soloist.clone(), m.soloist_dirs().0)
        };
        let Some(exe) = exe else { return };
        if key.is_empty() {
            return self.key.update(cx, |f, cx| f.fail(cx));
        }
        (self.busy, self.error) = (Busy::Solo, None);
        self.music.update(cx, |m, _| (m.soloist, m.here) = (None, None));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let r = cx.background_spawn(async move { solo::set_key(&exe, &data, &key) }).await;
            this.update(cx, |this, cx| {
                this.busy = Busy::No;
                if matches!(r, Ok(true)) {
                    this.keying = false;
                    this.key.update(cx, |f, cx| f.set_value("", cx));
                    this.music.update(cx, |m, cx| {
                        m.ended = None;
                        m.change(|p| p.keyed = true, cx);
                        m.open_soloist(cx);
                    });
                } else {
                    this.error = Some(tr!("music-solo-key-bad"));
                    this.key.update(cx, |f, cx| f.fail(cx));
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn remove_solo(&mut self, cx: &mut Context<Self>) {
        self.keying = false;
        let dir = self.music.update(cx, |m, cx| {
            (m.soloist, m.here, m.ended) = (None, None, None);
            m.change(|p| (p.soloist, p.version, p.keyed) = (None, String::new(), false), cx);
            m.dir.join("soloist")
        });
        // Its key and what it had kept go too.
        cx.background_spawn(async move {
            if let Err(e) = std::fs::remove_dir_all(&dir)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                crate::diag::warn("music: Soloist not removed", &[("error", crate::diag::err(&e))]);
            }
        })
        .detach();
        cx.notify();
    }

    // -- drawn ------------------------------------------------------------------------------------

    fn card_el(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let m = self.music.read(cx);
        let on = m.account != Account::Off;
        let (state, color) = match m.account {
            Account::Off => (tr!("cal-integ-not-connected"), t.text_muted),
            Account::Out => (tr!("music-signed-out"), t.warning),
            _ => (tr!("cal-integ-connected"), t.accent),
        };
        let tint = if on { t.accent } else { t.text_secondary };
        let text = if on && !m.prefs.name.is_empty() { m.prefs.name.clone() } else { tr!("music-card") };
        let b = if on { Button::new("mc-open", tr!("cal-integ-configure")).outline() } else { Button::new("mc-open", tr!("cal-acct-connect")).primary() };
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(t.space_3)
            .child(div().text_size(t.text_md).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(tr!("music-title")))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(t.space_3)
                    .p(t.space_3_5)
                    .rounded(t.radius_lg)
                    .border_1()
                    .border_color(t.border)
                    .bg(t.surface)
                    .child(div().flex_none().size(px(38.)).rounded(t.radius_md).bg(tint.opacity(0.12)).border_1().border_color(tint.opacity(0.24)).flex().items_center().justify_center().child(Icon::new(IconName::Music).size(px(19.)).color(tint)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child("Spotify"))
                            .child(div().truncate().text_size(t.text_xs).text_color(t.text_muted).child(text)),
                    )
                    .child(div().flex_none().text_size(t.text_xs).text_color(color).child(state))
                    .child(b.sm().on_click(cx.listener(|this, _, _, cx| this.open_page(cx)))),
            )
            .into_any_element()
    }

    fn steps_el(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let step = |n: usize, title: String, text: Option<String>, body: Option<AnyElement>| {
            let done = self.step > n;
            let ball = div()
                .flex_none()
                .size(px(26.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(if done { t.accent } else { t.accent_soft })
                .child(if done { Icon::new(IconName::Check).size(t.icon_sm).color(t.on_accent).into_any_element() } else { div().text_size(t.text_sm).text_color(t.accent).child((n + 1).to_string()).into_any_element() });
            div()
                .w_full()
                .flex()
                .items_start()
                .gap(t.space_3)
                .p(t.space_4)
                .when(n > 0, |d| d.border_t_1().border_color(t.border_subtle))
                .opacity(if self.step >= n { 1. } else { 0.5 })
                .child(ball)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(t.space_1)
                        .child(div().font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(title))
                        .children(text.filter(|_| !done).map(|s| div().text_size(t.text_sm).text_color(t.text_muted).child(s)))
                        .children(body.filter(|_| self.step == n).map(|b| slide_in(div().w_full().pt(t.space_2).child(b), ("mc-step", n), t, Edge::Top, px(6.), t.motion_base))),
                )
        };
        let error = self.error.clone().map(|e| div().pt(t.space_2).text_size(t.text_xs).text_color(t.danger_text).child(e));
        let make = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(t.space_2)
            .child(div().flex_1().min_w(px(300.)).px(t.space_3).h(t.control_md).flex().items_center().rounded(t.radius_md).border_1().border_color(t.border).bg(t.surface_sunken).font_family(t.mono.clone()).text_size(t.text_sm).text_color(t.text).child(auth::REDIRECT))
            .child(Button::new("mc-copy", if self.copied { tr!("music-copied") } else { tr!("common-copy") }).outline().sm().icon(if self.copied { IconName::Check } else { IconName::Copy }).on_click(cx.listener(|this, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(auth::REDIRECT.into()));
                this.copied = true;
                cx.notify();
            })))
            .child(Button::new("mc-dash", tr!("music-step-open")).outline().sm().trailing_icon(IconName::ExternalLink).on_click(|_, _, cx| crate::kinds::open_url(cx, DASHBOARD)))
            .child(Button::new("mc-next", tr!("music-step-next")).primary().sm().on_click(cx.listener(|this, _, window, cx| {
                this.step = 1;
                this.client.update(cx, |f, cx| f.focus(window, cx));
                cx.notify();
            })));
        let client = div()
            .w_full()
            .child(div().w_full().flex().items_center().gap(t.space_2).child(div().flex_1().min_w_0().child(self.client.clone())).child(Button::new("mc-client-ok", tr!("music-step-next")).primary().sm().on_click(cx.listener(|this, _, _, cx| this.client_done(cx)))))
            .children(error);
        let error = self.error.clone().map(|e| div().pt(t.space_2).text_size(t.text_xs).text_color(t.danger_text).child(e));
        let signing = self.busy == Busy::Signing;
        let enter = div()
            .w_full()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .child(Button::new("mc-in", if signing { tr!("music-sign-waiting") } else { tr!("music-sign-in") }).primary().sm().busy(signing).disabled(signing).on_click(cx.listener(|this, _, _, cx| this.sign_in(cx))))
                    .child(if signing {
                        Button::new("mc-stop", tr!("common-cancel")).ghost().sm().on_click(cx.listener(|this, _, _, cx| this.stop_signing(cx)))
                    } else {
                        Button::new("mc-again", tr!("music-step-other")).ghost().sm().on_click(cx.listener(|this, _, _, cx| {
                            (this.step, this.error) = (0, None);
                            cx.notify();
                        }))
                    }),
            )
            .children(error);
        SettingsSection::new("Spotify")
            .child(div().text_size(t.text_sm).text_color(t.text_muted).child(tr!("music-premium")))
            .child(
                div()
                    .w_full()
                    .rounded(t.radius_lg)
                    .border_1()
                    .border_color(t.border)
                    .bg(t.surface)
                    .child(step(0, tr!("music-step-app"), Some(tr!("music-step-app-text")), Some(make.into_any_element())))
                    .child(step(1, tr!("music-step-id"), None, Some(client.into_any_element())))
                    .child(step(2, tr!("music-step-in"), Some(tr!("music-step-in-text")), Some(enter.into_any_element()))),
            )
            .into_any_element()
    }

    fn solo_el(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let m = self.music.read(cx);
        let (has, keyed, version, ended) = (m.prefs.soloist.is_some(), m.prefs.keyed, m.prefs.version.clone(), m.ended);
        let paired = m.here.as_ref().map(|h| h.what.paired);
        let busy = self.busy == Busy::Solo;
        let choose = |id: &'static str, text: String, cx: &mut Context<Self>| Button::new(id, text).sm().busy(busy).disabled(busy).on_click(cx.listener(|this, _, _, cx| this.choose_solo(cx)));
        let mut group = SettingsGroup::new();
        if !has {
            let ctl = div()
                .flex()
                .gap(t.space_2)
                .child(Button::new("mc-solo-get", tr!("music-solo-download")).outline().sm().trailing_icon(IconName::ExternalLink).on_click(|_, _, cx| crate::kinds::open_url(cx, solo::DOWNLOAD)))
                .child(choose("mc-solo-pick", tr!("music-solo-choose"), cx).primary());
            let mut row = SettingsRow::new("Spotify Soloist").description(tr!("music-solo-text")).control(ctl);
            if let Some(e) = &self.error {
                row = row.below(div().text_size(t.text_xs).text_color(t.danger_text).child(e.clone()));
            }
            group = group.row(only_here(row, cx));
        } else {
            let state = match (ended, keyed, paired) {
                (Some(End::Expired), ..) => tr!("music-solo-expired"),
                (Some(End::Failed), ..) => tr!("music-solo-failed"),
                (_, false, _) => tr!("music-solo-no-key"),
                (_, _, Some(false)) => tr!("music-solo-pair", name = super::NAME),
                (_, _, Some(true)) => tr!("music-solo-ready"),
                _ => tr!("music-solo-closed"),
            };
            let ctl = Button::new("mc-solo-rm", tr!("common-remove")).outline().sm().on_click(cx.listener(|this, _, _, cx| this.remove_solo(cx)));
            group = group.row(only_here(SettingsRow::new("Spotify Soloist").description(state).danger(ended.is_some()).control(ctl), cx));
            let mut row = SettingsRow::new(tr!("music-solo-key")).description(if keyed { tr!("music-solo-key-kept") } else { tr!("music-solo-key-text") }).control(
                div()
                    .flex()
                    .gap(t.space_2)
                    .child(Button::new("mc-key-get", tr!("music-solo-key-get")).ghost().sm().trailing_icon(IconName::ExternalLink).on_click(|_, _, cx| crate::kinds::open_url(cx, solo::KEYS)))
                    .children((!self.keying).then(|| {
                        Button::new("mc-key-put", if keyed { tr!("music-change") } else { tr!("music-solo-key-put") }).outline().sm().on_click(cx.listener(|this, _, window, cx| {
                            (this.keying, this.error) = (true, None);
                            this.key.update(cx, |f, cx| f.focus(window, cx));
                            cx.notify();
                        }))
                    })),
            );
            if self.keying {
                row = row.below(
                    div()
                        .w_full()
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .gap(t.space_2)
                                .child(div().flex_1().min_w_0().child(self.key.clone()))
                                .child(Button::new("mc-key-ok", tr!("common-save")).primary().sm().busy(busy).disabled(busy).on_click(cx.listener(|this, _, _, cx| this.key_done(cx)))),
                        )
                        .children(self.error.clone().map(|e| div().pt(t.space_2).text_size(t.text_xs).text_color(t.danger_text).child(e))),
                );
            }
            group = group.row(row);
            let ctl = div()
                .flex()
                .gap(t.space_2)
                .child(Button::new("mc-solo-new", tr!("music-solo-download")).ghost().sm().trailing_icon(IconName::ExternalLink).on_click(|_, _, cx| crate::kinds::open_url(cx, solo::DOWNLOAD)))
                .child(choose("mc-solo-other", tr!("music-solo-choose"), cx).outline());
            group = group.row(SettingsRow::new(tr!("music-solo-version", v = version)).description(tr!("music-solo-90")).control(ctl));
        }
        SettingsSection::new(tr!("music-solo-title")).child(group).into_any_element()
    }

    fn page_el(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let strong = t.text_strong;
        let back = folio_ui::tap("mc-back")
            .flex()
            .items_center()
            .gap(t.space_1)
            .text_size(t.text_sm)
            .text_color(t.text_muted)
            .cursor_pointer()
            .hover(move |s| s.text_color(strong))
            .child(Icon::new(IconName::ArrowLeft).size(t.icon_sm).color(t.text_muted))
            .child(tr!("cal-integ-title"))
            .on_click(cx.listener(|this, _, _, cx| this.close_page(cx)));
        let m = self.music.clone();
        let p = self.music.read(cx).prefs.clone();
        let account = self.music.read(cx).account;
        let toggle = |id: &'static str, on: bool, f: fn(&mut super::Prefs, bool)| {
            let m = m.clone();
            Switch::new(id, on).on_change(move |v, _, cx| m.update(cx, |m, cx| m.change(|p| f(p, v), cx)))
        };
        let mut col = div().w_full().flex().flex_col().gap(t.space_6).child(div().flex().child(back));
        if matches!(account, Account::Off | Account::Out) {
            col = col.child(self.steps_el(t, cx));
            if account == Account::Out {
                let name = if p.name.is_empty() { "Spotify".to_string() } else { p.name.clone() };
                col = col.child(SettingsGroup::new().row(self.who_el(name, t, cx)));
            }
        } else {
            let name = if p.name.is_empty() { "Spotify".to_string() } else { p.name.clone() };
            let mut who = SettingsGroup::new();
            who = who.row(self.who_el(name, t, cx));
            who = who.row(SettingsRow::new(tr!("music-words-show")).description(tr!("music-words-where")).control(toggle("mc-words", p.lyrics, |p, v| p.lyrics = v)));
            let zen = p.zen.as_ref().map(|z| z.name.clone()).unwrap_or_else(|| tr!("music-zen-nothing"));
            let zen = SettingsGroup::new()
                .row(SettingsRow::new(tr!("music-zen-put")).control(Button::new("mc-zen", zen).outline().sm().trailing_icon(IconName::ChevronDown).on_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                    let (app, at) = (this.app.clone(), gpui::point(ev.position().x - px(200.), ev.position().y + px(16.)));
                    this.music.update(cx, |m, cx| {
                        if !matches!(m.zen_lists, Load::Ready(_)) {
                            m.want_zen_lists(cx);
                        }
                    });
                    cx.defer(move |cx| {
                        app.update(cx, |a, cx| a.open_menu(MenuKind::Music(MusicMenu::Zen), at, cx)).ok();
                    });
                }))))
                .row(SettingsRow::new(tr!("music-zen-stop")).control(toggle("mc-zen-stop", p.zen_stop, |p, v| p.zen_stop = v)));
            col = col
                .child(SettingsSection::new("Spotify").child(who))
                .child(self.solo_el(t, cx))
                .child(SettingsSection::new(tr!("music-zen-title")).child(zen));
        }
        let others = SettingsGroup::new().row(only_here(
            SettingsRow::new(tr!("music-others"))
                .description(if cfg!(target_os = "macos") { tr!("music-others-mac") } else { tr!("music-others-text") })
                .control(Switch::new("mc-others", p.others).on_change(move |v, _, cx| {
                    m.update(cx, |m, cx| {
                        m.other = None;
                        m.change(|p| p.others = v, cx);
                    })
                })),
            cx,
        ));
        col = col.child(SettingsSection::new(tr!("music-others-title")).child(others));
        slide_in(col, "mc-page", t, Edge::Right, px(14.), Duration::from_millis(1).max(t.motion_base)).into_any_element()
    }

    /// The account, and leaving it.
    fn who_el(&self, name: String, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        if self.leaving {
            return self.leave_el(t, cx);
        }
        let out = Button::new("mc-out", tr!("music-disconnect")).outline().sm().on_click(cx.listener(|this, _, _, cx| {
            this.leaving = true;
            cx.notify();
        }));
        only_here(SettingsRow::new(name).control(out), cx).into_any_element()
    }

    fn leave_el(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        crate::ask::ask_row(
            "mc-leave".to_string(),
            tr!("music-disconnect-ask"),
            tr!("music-disconnect-text"),
            Button::new("mc-leave-no", tr!("common-cancel")).ghost().sm().on_click(cx.listener(|this, _: &ClickEvent, _: &mut Window, cx| {
                this.leaving = false;
                cx.notify();
            })),
            Button::new("mc-leave-yes", tr!("music-disconnect")).danger().sm().on_click(cx.listener(|this, _, _, cx| {
                (this.leaving, this.step, this.copied) = (false, 0, false);
                this.client.update(cx, |f, cx| f.set_value("", cx));
                this.music.update(cx, |m, cx| m.leave(cx));
                cx.notify();
            })),
            true,
            t,
        )
    }
}

impl Render for MusicCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.in_page(cx) && !self.page {
            let me = cx.weak_entity();
            cx.defer(move |cx| {
                me.update(cx, |this, cx| this.open_page(cx)).ok();
            });
        }
        let t = tokens(cx).clone();
        if self.page { self.page_el(&t, cx) } else { self.card_el(&t, cx) }
    }
}
