//! The player at the foot of the sidebar, folded or open, and the menus of the music.

use folio_i18n::tr;
use folio_music::Repeat;
use folio_ui::forms::Slider;
use folio_ui::motion::{Edge, slide_in};
use folio_ui::overlays::{Menu, MenuItem, MenuSeparator};
use folio_ui::prelude::*;
use folio_ui::{Tokens, tap, tokens};
use gpui::prelude::*;
use gpui::{AnyElement, App, ClickEvent, Context, Entity, FontWeight, Pixels, Point, Window, div, point, px};

use super::{Load, Music, MusicMenu, Now, covers, music};
use crate::app::{FolioApp, MenuKind};
use crate::screens::MainView;

pub(super) fn clock(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// The round button.
pub(super) fn play_button(id: &'static str, on: bool, side: Pixels, t: &Tokens, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> AnyElement {
    tap(id)
        .size(side)
        .flex_none()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(t.accent)
        .cursor_pointer()
        .tooltip(folio_ui::primitives::Tooltip::text(if on { tr!("music-pause") } else { tr!("music-play") }))
        .child(Icon::new(if on { IconName::Pause } else { IconName::Play }).size(side * 0.42).color(t.on_accent))
        .on_click(f)
        .into_any_element()
}

/// Where the song is, to be moved.
pub(super) fn progress(id: &'static str, m: &Entity<Music>, n: &Now, t: &Tokens, cx: &App) -> AnyElement {
    let slid = m.read(cx).slid(true);
    let at = slid.map_or(n.at_ms, |s| i64::from(s) * 1000);
    let small = |s: String| div().flex_none().text_size(t.text_xs).text_color(t.text_muted).child(s);
    let row = div().w_full().flex().items_center().gap(t.space_2);
    if n.ms <= 0 {
        return row.child(small(clock(at))).into_any_element();
    }
    let m = m.clone();
    let bar = Slider::new(id, 0, (n.ms / 1000) as u32, (at / 1000) as u32)
        .disabled(!n.seek)
        .value_label(|v| clock(i64::from(v) * 1000).into())
        .on_change(move |v, _, cx| m.update(cx, |m, cx| m.slide(true, v, cx)));
    row.child(small(clock(at))).child(div().flex_1().min_w_0().child(bar)).child(small(clock(n.ms))).into_any_element()
}

pub(super) fn repeat_icon(r: Repeat) -> (IconName, String, Repeat) {
    match r {
        Repeat::Off => (IconName::Repeat, tr!("music-repeat-off"), Repeat::All),
        Repeat::All => (IconName::Repeat, tr!("music-repeat-all"), Repeat::One),
        Repeat::One => (IconName::RepeatOne, tr!("music-repeat-one"), Repeat::Off),
    }
}

/// Above what was pressed: they are near the foot of the window.
pub(super) fn above(ev: &ClickEvent, rows: usize, t: &Tokens) -> Point<Pixels> {
    let h = t.tree_row * rows as f32 + t.space_6;
    point(ev.position().x - px(12.), (ev.position().y - h).max(px(8.)))
}

/// The list the zen mode puts.
fn zen_pick(m: &Entity<Music>, z: Option<folio_music::Shelf>, cx: &Context<FolioApp>) -> Box<dyn Fn(&ClickEvent, &mut Window, &mut App)> {
    let m = m.clone();
    let app = cx.weak_entity();
    Box::new(move |_, _, cx| {
        app.update(cx, |a, cx| a.close_menu(cx)).ok();
        let z = z.clone();
        m.update(cx, |m, cx| m.change(|p| p.zen = z, cx));
    })
}

/// Draw `v` again when what sounds changes.
pub fn watch<V: 'static>(cx: &mut Context<V>) -> Option<gpui::Subscription> {
    let m = music(cx)?;
    Some(cx.observe(&m, |_, _, cx| cx.notify()))
}

/// Whether there is an account. `None`: here there is no music.
pub fn connected(cx: &App) -> Option<bool> {
    Some(music(cx)?.read(cx).connected())
}

/// What sounds, for Home.
pub fn home_card(t: &Tokens, scale: f32, cx: &mut App) -> Option<AnyElement> {
    let m = music(cx)?;
    let n = m.read(cx).now()?;
    let to = |f: fn(&mut Music, &mut Context<Music>)| {
        let m = m.clone();
        move |_: &ClickEvent, _: &mut Window, cx: &mut App| m.update(cx, |m, cx| f(m, cx))
    };
    let cover = covers::cover(&m, &n.pic, t.control_lg * 1.4, t.radius_md, t, scale, cx);
    let words = div()
        .flex_1()
        .min_w_0()
        .child(div().truncate().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(n.title.clone()))
        .child(div().truncate().text_size(t.text_xs).text_color(t.text_muted).child(n.by.clone()));
    let keys = div()
        .flex()
        .items_center()
        .justify_center()
        .gap(t.space_2)
        .child(IconButton::new("home-music-prev", IconName::SkipBack).sm().disabled(!n.previous).tooltip(tr!("music-previous")).on_click(to(|m, cx| m.skip(false, cx))))
        .child(play_button("home-music-play", n.on, t.control_md, t, to(|m, cx| m.toggle(cx))))
        .child(IconButton::new("home-music-next", IconName::SkipForward).sm().disabled(!n.next).tooltip(tr!("music-next")).on_click(to(|m, cx| m.skip(true, cx))));
    let card = div().w_full().p(t.space_3).flex().flex_col().gap(t.space_2).rounded(t.radius_lg).border_1().border_color(t.border).bg(t.surface);
    Some(card.child(div().flex().items_center().gap(t.space_3).child(cover).child(words)).child(progress("home-music-at", &m, &n, t, cx)).child(keys).into_any_element())
}

impl FolioApp {
    /// While something sounds or is paused.
    pub(crate) fn render_player(&self, t: &Tokens, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (scale, height) = (window.scale_factor(), window.viewport_size().height);
        let m = music(cx)?;
        let n = m.read(cx).now()?;
        let open = m.read(cx).unfolded;
        let to = |m: &Entity<Music>, f: fn(&mut Music, &mut Context<Music>)| {
            let m = m.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| m.update(cx, |m, cx| f(m, cx))
        };
        let words = |big: bool| {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().w_full().truncate().text_size(if big { t.text_md } else { t.text_sm }).font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(n.title.clone()))
                .child(div().w_full().truncate().text_size(t.text_xs).text_color(t.text_muted).child(n.by.clone()))
        };
        let next = IconButton::new("player-next", IconName::SkipForward).sm().disabled(!n.next).tooltip(tr!("music-next")).on_click(to(&m, |m, cx| m.skip(true, cx)));
        // The cover goes to the music; of another application there is nothing there to see.
        let spotify = !n.other;
        let art = |side: Pixels, big: bool, cx: &mut Context<Self>| {
            let c = covers::cover(&m, &n.pic, side, if big { t.radius_md } else { t.radius_sm }, t, scale, cx);
            tap(if big { "player-cover-big" } else { "player-cover" })
                .flex_none()
                .rounded(t.radius_sm)
                .when(spotify, |d| {
                    d.cursor_pointer().tooltip(folio_ui::primitives::Tooltip::text(tr!("music-title"))).on_click(cx.listener(move |this, _, _, cx| if big { this.show_player(cx) } else { this.show_music(cx) }))
                })
                .child(c)
        };
        let card = div().w_full().p(t.space_2).rounded(t.radius_lg).border_1().border_color(t.border).bg(t.surface);
        if !open {
            let row = card
                .flex()
                .items_center()
                .gap(t.space_2)
                .child(art(t.control_lg, false, cx))
                .child(tap("player-open").flex_1().min_w_0().cursor_pointer().tooltip(folio_ui::primitives::Tooltip::text(format!("{} · {}", n.title, n.by))).child(words(false)).on_click(to(&m, |m, cx| {
                    m.unfolded = true;
                    cx.notify();
                })))
                .child(
                    IconButton::new("player-pp", if n.on { IconName::Pause } else { IconName::Play })
                        .sm()
                        .tooltip(if n.on { tr!("music-pause") } else { tr!("music-play") })
                        .on_click(to(&m, |m, cx| m.toggle(cx))),
                )
                .child(next);
            return Some(slide_in(row, "player-folded", t, Edge::Bottom, px(8.), t.motion_base).into_any_element());
        }
        let track = n.track.clone();
        let into_page = self.screens.main == MainView::Page && self.current_page_id().is_some();
        let head = div()
            .w_full()
            .flex()
            .items_center()
            .justify_end()
            .gap(t.space_1)
            .when(into_page, |d| {
                d.child(IconButton::new("player-into", IconName::Plus).sm().tooltip(tr!("music-into-page")).on_click(cx.listener(move |this, _, _, cx| match &track {
                    Some(tr) => this.music_into_page(tr, cx),
                    None => this.other_into_page(cx),
                })))
            })
            .child(IconButton::new("player-fold", IconName::ChevronDown).sm().tooltip(tr!("music-fold")).on_click(to(&m, |m, cx| {
                m.unfolded = false;
                cx.notify();
            })));
        let side = t.sidebar - t.space_3 * 2. - t.space_2 * 2. - px(3.);
        // In a low window the tree keeps its place: a smaller cover, or none.
        let side = side.min(px(280.)).min(height - px(560.));
        let shuffle = n.shuffle;
        let row = div()
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .gap(t.space_2)
            .when(spotify, |d| {
                let m = m.clone();
                d.child(IconButton::new("player-shuffle", IconName::Shuffle).sm().selected(shuffle).tooltip(tr!("music-shuffle")).on_click(move |_, _, cx| m.update(cx, |m, cx| m.set_shuffle(!shuffle, cx))))
            })
            .child(IconButton::new("player-prev", IconName::SkipBack).sm().disabled(!n.previous).tooltip(tr!("music-previous")).on_click(to(&m, |m, cx| m.skip(false, cx))))
            .child(play_button("player-play", n.on, t.control_lg, t, to(&m, |m, cx| m.toggle(cx))))
            .child(next)
            .when(spotify, |d| {
                d.child(IconButton::new("player-places", IconName::Speaker).sm().tooltip(tr!("music-places")).on_click(cx.listener(|this, ev: &ClickEvent, _, cx| this.open_places(ev, cx))))
            });
        let col = card
            .flex()
            .flex_col()
            .gap(t.space_2)
            .child(head)
            .when(side >= px(90.), |d| d.child(div().w_full().flex().justify_center().child(art(side, true, cx))))
            .child(tap("player-words").w_full().when(spotify, |d| d.cursor_pointer().on_click(cx.listener(|this, _, _, cx| this.show_player(cx)))).child(words(true)))
            .child(progress("player-at", &m, &n, t, cx))
            .child(row);
        Some(slide_in(col, "player-unfolded", t, Edge::Bottom, px(14.), t.motion_base).into_any_element())
    }

    pub(crate) fn open_places(&mut self, ev: &ClickEvent, cx: &mut Context<Self>) {
        let Some(m) = music(cx) else { return };
        let rows = m.update(cx, |m, cx| {
            m.want_places(cx);
            m.places.ready().map_or(2, Vec::len) + 2
        });
        let at = above(ev, rows, tokens(cx));
        self.open_menu(MenuKind::Music(MusicMenu::Places), at, cx);
    }

    pub(crate) fn music_menu(&self, what: &MusicMenu, cx: &mut Context<Self>) -> Menu {
        let t = tokens(cx).clone();
        let menu = Menu::new().width(t.menu_width);
        let Some(m) = music(cx) else { return menu };
        match what {
            MusicMenu::Song(track) => {
                let (a, b, c, d) = (track.clone(), track.clone(), track.clone(), track.clone());
                let (m1, m2) = (m.clone(), m.clone());
                menu.entry(MenuItem::new(tr!("music-add-queue")).icon(IconName::List).on_click(cx.listener(move |this, _, _, cx| {
                    this.close_menu(cx);
                    m1.update(cx, |m, cx| m.add(&a.uri, cx));
                    this.toast_info(tr!("music-added"), cx);
                })))
                .entry(MenuItem::new(tr!("music-like")).icon(IconName::Heart).on_click(cx.listener(move |this, _, _, cx| {
                    this.close_menu(cx);
                    m2.update(cx, |m, cx| m.like(&b.uri, true, cx));
                    this.toast_info(tr!("music-liked"), cx);
                })))
                .entry(MenuItem::new(tr!("music-into-page")).icon(IconName::Plus).disabled(self.current_page_id().is_none()).on_click(cx.listener(move |this, _, _, cx| {
                    this.close_menu(cx);
                    this.music_into_page(&c, cx);
                })))
                .entry(MenuSeparator)
                .entry(MenuItem::new(tr!("music-open-spotify")).icon(IconName::ExternalLink).on_click(cx.listener(move |this, _, _, cx| {
                    this.close_menu(cx);
                    if let Some(u) = folio_music::open_url(&d.uri) {
                        crate::kinds::open_url(cx, &u);
                    }
                })))
            }
            MusicMenu::Places => {
                let (has, here) = (m.read(cx).has_soloist(), m.read(cx).is_here());
                let places = m.read(cx).places.clone();
                let mut menu = menu.width(t.menu_width.max(px(240.)));
                if has {
                    let m = m.clone();
                    menu = menu.entry(MenuItem::new(tr!("music-this-device")).icon(IconName::Laptop).checked(here).on_click(cx.listener(move |this, _, _, cx| {
                        this.close_menu(cx);
                        m.update(cx, |m, cx| m.sound_at(None, cx));
                    })));
                }
                match places {
                    Load::Waiting => menu = menu.entry(MenuItem::new(tr!("music-looking")).disabled(true)),
                    Load::Failed(e) => menu = menu.entry(MenuItem::new(e.message()).disabled(true)),
                    Load::Ready(all) => {
                        // (this computer's player may be among them)
                        let all: Vec<_> = all.into_iter().filter(|d| !(has && d.name == super::NAME)).collect();
                        if all.is_empty() && !has {
                            menu = menu.entry(MenuItem::new(tr!("music-nowhere-short")).disabled(true));
                        }
                        for d in all {
                            let icon = match d.kind.as_str() {
                                "Computer" => IconName::Monitor,
                                "Smartphone" | "Tablet" => IconName::Smartphone,
                                _ => IconName::Speaker,
                            };
                            let m = m.clone();
                            menu = menu.entry(MenuItem::new(d.name.clone()).icon(icon).checked(d.active && !here).on_click(cx.listener(move |this, _, _, cx| {
                                this.close_menu(cx);
                                m.update(cx, |m, cx| m.sound_at(Some(d.clone()), cx));
                            })));
                        }
                    }
                }
                menu
            }
            MusicMenu::Zen => {
                let now = m.read(cx).prefs.zen.clone();
                let lists = m.read(cx).zen_lists.clone();
                let liked = folio_music::Shelf { kind: folio_music::Kind::Liked, name: tr!("music-liked-songs"), ..Default::default() };
                let mut menu = menu
                    .width(px(280.))
                    .entry(MenuItem::new(tr!("music-zen-nothing")).checked(now.is_none()).on_click(zen_pick(&m, None, cx)))
                    .entry(MenuSeparator)
                    .entry(MenuItem::new(liked.name.clone()).icon(IconName::Heart).checked(now.as_ref().is_some_and(|z| z.kind == folio_music::Kind::Liked)).on_click(zen_pick(&m, Some(liked), cx)));
                match lists {
                    Load::Waiting => menu = menu.entry(MenuItem::new(tr!("music-looking")).disabled(true)),
                    Load::Failed(e) => menu = menu.entry(MenuItem::new(e.message()).disabled(true)),
                    Load::Ready(all) => {
                        for l in all {
                            let on = now.as_ref().is_some_and(|z| z.uri == l.uri);
                            menu = menu.entry(MenuItem::new(l.name.clone()).icon(IconName::Music).checked(on).on_click(zen_pick(&m, Some(l), cx)));
                        }
                    }
                }
                menu
            }
        }
    }
}
