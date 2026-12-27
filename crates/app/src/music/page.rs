//! The tab: Inicio, Buscar and Biblioteca, what is inside of a list, an album or an artist, and the big player.

use folio_i18n::tr;
use folio_music::spotify::Found;
use folio_music::{Error, Kind, Shelf, Track};
use folio_ui::forms::{Segmented, Slider};
use folio_ui::motion::{Edge, fade_in, glided, replay_id, slide_in, stagger};
use folio_ui::surfaces::EmptyState;
use folio_ui::prelude::*;
use folio_ui::primitives::{Button, Tooltip};
use folio_ui::{Tokens, mix, tap, tokens};
use gpui::prelude::*;
use gpui::{AnyElement, App, ClickEvent, Context, Entity, FontWeight, ListAlignment, ListState, MouseButton, Pixels, ScrollHandle, SharedString, Subscription, Task, WeakEntity, Window, div, list, px};
use web_time::{Duration, Instant};

use super::bar::{clock, play_button, progress, repeat_icon};
use super::{Account, Load, Music, MusicMenu, Now, Pic, covers};
use crate::app::{FolioApp, MenuKind};
use crate::field::{FieldEvent, TextField};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Home,
    Search,
    Library,
}

enum Place {
    Tabs,
    Shelf(Box<Inside>),
    Player,
}

/// What is inside of a shelf.
struct Inside {
    shelf: Shelf,
    songs: Vec<Track>,
    /// Where the next ones begin; `None`: they are all here.
    next: Option<usize>,
    reading: bool,
    failed: Option<Error>,
    /// Of an artist.
    albums: Vec<Shelf>,
    list: ListState,
}

/// All of the person's.
#[derive(Default)]
struct Mine {
    liked: Option<u32>,
    lists: Vec<Shelf>,
    albums: Vec<Shelf>,
    artists: Vec<Shelf>,
}

pub struct MusicPage {
    app: WeakEntity<FolioApp>,
    music: Entity<Music>,
    tab: Tab,
    place: Place,
    /// What was inside of what.
    back: Vec<Place>,
    home: Option<(Load<(Vec<Shelf>, Vec<Track>)>, Instant)>,
    mine: Option<Load<Mine>>,
    query: Entity<TextField>,
    found: Option<(String, Load<Found>)>,
    typing: Option<Task<()>>,
    /// The queue in the place of the lyrics.
    queue: bool,
    words: ScrollHandle,
    /// The person moved the lyrics: they are left alone for a moment.
    hands: Option<Instant>,
    epoch: usize,
    scale: f32,
    _subs: [Subscription; 2],
}

const OLD: Duration = Duration::from_secs(5 * 60);

impl MusicPage {
    pub fn new(app: WeakEntity<FolioApp>, music: Entity<Music>, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| TextField::plain("music-query", &tr!("music-search-hint"), cx).icon(IconName::Search));
        let subs = [
            cx.observe(&music, |this, m, cx| {
                // Connected, or another account, while the tab was open.
                if !m.read(cx).connected() && this.home.is_some() {
                    (this.home, this.mine, this.found, this.place) = (None, None, None, Place::Tabs);
                    this.back.clear();
                } else if m.read(cx).connected() && this.home.is_none() && m.read(cx).seen {
                    this.read_tab(cx);
                }
                cx.notify();
            }),
            cx.subscribe(&query, |this, _, ev: &FieldEvent, cx| match ev {
                FieldEvent::Changed => this.search(Duration::from_millis(350), cx),
                FieldEvent::Submit => this.search(Duration::ZERO, cx),
                FieldEvent::Escape => {}
            }),
        ];
        Self {
            app,
            queue: !music.read(cx).prefs.lyrics,
            music,
            tab: Tab::Home,
            place: Place::Tabs,
            back: Vec::new(),
            home: None,
            mine: None,
            query,
            found: None,
            typing: None,
            words: ScrollHandle::new(),
            hands: None,
            epoch: 0,
            scale: 1.,
            _subs: subs,
        }
    }

    /// The tab is seen.
    pub fn shown(&mut self, cx: &mut Context<Self>) {
        self.music.update(cx, |m, cx| {
            m.seen = true;
            m.open_soloist(cx);
        });
        self.read_tab(cx);
    }

    pub fn show_player(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.place, Place::Player) {
            self.go(Place::Player, cx);
        }
        self.music.update(cx, |m, cx| {
            m.want_queue(cx);
            m.want_words(cx);
        });
    }

    fn go(&mut self, to: Place, cx: &mut Context<Self>) {
        let was = std::mem::replace(&mut self.place, to);
        self.back.push(was);
        self.epoch += 1;
        cx.notify();
    }

    fn go_back(&mut self, cx: &mut Context<Self>) {
        self.place = self.back.pop().unwrap_or(Place::Tabs);
        self.epoch += 1;
        cx.notify();
    }

    fn set_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        self.tab = tab;
        self.epoch += 1;
        self.read_tab(cx);
        if tab == Tab::Search {
            self.query.update(cx, |q, cx| q.focus(window, cx));
        }
        cx.notify();
    }

    fn ask<T: Send + 'static>(&self, f: impl FnOnce(&folio_music::spotify::Client) -> Result<T, Error> + Send + 'static, then: impl FnOnce(&mut Self, Result<T, Error>, &mut Context<Self>) + 'static, cx: &mut Context<Self>) {
        let me = cx.weak_entity();
        self.music.update(cx, |m, cx| {
            m.ask(
                f,
                move |_, r, cx| {
                    // (this view looks at the music: not from inside of it)
                    cx.defer(move |cx| {
                        me.update(cx, |this, cx| {
                            then(this, r, cx);
                            cx.notify();
                        })
                        .ok();
                    });
                },
                cx,
            )
        });
    }

    fn read_tab(&mut self, cx: &mut Context<Self>) {
        if !self.music.read(cx).connected() {
            return;
        }
        match self.tab {
            Tab::Home => {
                let fresh = self.home.as_ref().is_some_and(|(l, when)| !matches!(l, Load::Failed(_)) && when.elapsed() < OLD);
                if fresh {
                    return;
                }
                // What there was stays while the new comes.
                match &mut self.home {
                    Some((Load::Ready(_), when)) => *when = Instant::now(),
                    h => *h = Some((Load::Waiting, Instant::now())),
                }
                self.ask(
                    |c| Ok((c.lists(20)?, c.recent().unwrap_or_default())),
                    |this, r, _| {
                        if r.is_ok() || !matches!(this.home, Some((Load::Ready(_), _))) {
                            this.home = Some((Load::of(r), Instant::now()));
                        }
                    },
                    cx,
                );
            }
            Tab::Library => {
                if matches!(self.mine, Some(Load::Ready(_) | Load::Waiting)) {
                    return;
                }
                self.mine = Some(Load::Waiting);
                self.ask(
                    |c| Ok(Mine { lists: c.lists(300)?, liked: c.liked_count().ok(), albums: c.albums(200).unwrap_or_default(), artists: c.artists().unwrap_or_default() }),
                    |this, r, _| this.mine = Some(Load::of(r)),
                    cx,
                );
            }
            Tab::Search => {}
        }
    }

    fn search(&mut self, wait: Duration, cx: &mut Context<Self>) {
        let words = self.query.read(cx).value().trim().to_string();
        if words.is_empty() {
            (self.found, self.typing) = (None, None);
            return cx.notify();
        }
        if self.found.as_ref().is_some_and(|f| f.0 == words && !matches!(f.1, Load::Failed(_))) {
            return;
        }
        self.typing = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |this, cx| {
                if this.found.is_none() {
                    this.found = Some((words.clone(), Load::Waiting));
                    cx.notify();
                }
                let w = words.clone();
                this.ask(
                    move |c| c.search(&w),
                    move |this, r, cx| {
                        // (another thing may have been typed)
                        if this.query.read(cx).value().trim() == words {
                            this.found = Some((words, Load::of(r)));
                        }
                    },
                    cx,
                );
            })
            .ok();
        }));
    }

    fn open(&mut self, shelf: Shelf, cx: &mut Context<Self>) {
        let list = ListState::new(1, ListAlignment::Top, px(500.));
        self.go(Place::Shelf(Box::new(Inside { shelf, songs: Vec::new(), next: Some(0), reading: false, failed: None, albums: Vec::new(), list })), cx);
        self.read_more(cx);
    }

    fn read_more(&mut self, cx: &mut Context<Self>) {
        let Place::Shelf(i) = &mut self.place else { return };
        let Some(from) = i.next.filter(|_| !i.reading) else { return };
        (i.reading, i.failed) = (true, None);
        let (shelf, uri, kind) = (i.shelf.clone(), i.shelf.uri.clone(), i.shelf.kind);
        self.ask(
            move |c| if shelf.kind == Kind::Artist { Ok((Default::default(), c.albums_of(&shelf.uri)?)) } else { Ok((c.songs(&shelf, from)?, Vec::new())) },
            move |this, r, _| {
                let Place::Shelf(i) = &mut this.place else { return };
                if i.shelf.uri != uri || i.shelf.kind != kind || i.next != Some(from) {
                    return;
                }
                i.reading = false;
                match r {
                    Ok((s, albums)) => {
                        i.songs.extend(s.tracks);
                        i.next = s.next;
                        i.shelf.count = i.shelf.count.or(s.total);
                        i.albums = albums;
                        let old = i.list.item_count();
                        // The head, the songs and, at the end, what is still to come.
                        i.list.splice(1..old, i.songs.len() + 1);
                    }
                    Err(e) => {
                        i.failed = Some(e);
                        let old = i.list.item_count();
                        i.list.splice(1..old, i.songs.len() + 1);
                    }
                }
            },
            cx,
        );
    }

    fn with_app(&self, cx: &mut Context<Self>, f: impl FnOnce(&mut FolioApp, &mut Context<FolioApp>) + 'static) {
        let app = self.app.clone();
        cx.defer(move |cx| {
            app.update(cx, f).ok();
        });
    }

    // -- pieces -----------------------------------------------------------------------------------

    fn cover(&self, s: &Shelf, side: Pixels, radius: Pixels, t: &Tokens, cx: &mut App) -> gpui::Div {
        if s.kind == Kind::Liked {
            return covers::liked(side, radius, t);
        }
        let radius = if s.kind == Kind::Artist { side / 2. } else { radius };
        covers::cover(&self.music, &Pic::Web(s.cover.clone()), side, radius, t, self.scale, cx)
    }

    fn two(t: &Tokens, a: impl Into<SharedString>, b: impl Into<SharedString>) -> gpui::Div {
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(div().w_full().truncate().font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(a.into()))
            .child(div().w_full().truncate().text_size(t.text_sm).text_color(t.text_muted).child(b.into()))
    }

    fn what(s: &Shelf) -> String {
        let kind = match s.kind {
            Kind::List | Kind::Liked => tr!("music-list"),
            Kind::Album => tr!("music-album"),
            Kind::Artist => tr!("music-artist"),
        };
        let count = s.count.filter(|_| s.kind != Kind::Artist).map(|n| tr!("music-songs-n", n = n));
        let by = Some(s.by.clone()).filter(|b| !b.is_empty() && s.kind == Kind::Album);
        [(s.kind != Kind::Liked).then_some(kind), by, count].into_iter().flatten().collect::<Vec<_>>().join(" · ")
    }

    fn liked_shelf(count: Option<u32>) -> Shelf {
        Shelf { kind: Kind::Liked, name: tr!("music-liked-songs"), count, ..Default::default() }
    }

    /// One of a grid.
    fn item(&self, id: String, s: &Shelf, side: Pixels, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let (open, play) = (s.clone(), s.clone());
        let group = SharedString::from(format!("g-{id}"));
        let button = tap(SharedString::from(format!("p-{id}")))
            .absolute()
            .right(t.space_2)
            .bottom(t.space_2)
            .size(t.control_lg)
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(t.accent)
            .shadow_md()
            .tooltip(Tooltip::text(tr!("music-play")))
            .child(Icon::new(IconName::Play).size(t.icon_md).color(t.on_accent))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.music.update(cx, |m, cx| m.play_shelf(&play, cx));
            }));
        let button = folio_ui::touch::hidden(button).group_hover(group.clone(), |s| s.visible());
        let hover = t.surface_hover;
        tap(SharedString::from(id))
            .group(group)
            .flex_none()
            .w(side + t.space_2 * 2.)
            .p(t.space_2)
            .rounded(t.radius_lg)
            .cursor_pointer()
            .hover(move |d| d.bg(hover))
            .child(div().relative().child(self.cover(s, side, t.radius_md, t, cx)).when(s.kind != Kind::Artist, |d| d.child(button)))
            .child(div().pt(t.space_2).child(Self::two(t, s.name.clone(), Self::what(s))))
            .on_click(cx.listener(move |this, _, _, cx| this.open(open.clone(), cx)))
            .into_any_element()
    }

    /// One of a list.
    fn line(&self, id: String, s: &Shelf, side: Pixels, t: &Tokens, cx: &mut Context<Self>) -> folio_ui::Tap {
        let open = s.clone();
        let hover = t.surface_hover;
        tap(SharedString::from(id))
            .w_full()
            .flex()
            .items_center()
            .gap(t.space_3)
            .px(t.space_2)
            .py(t.space_1_5)
            .rounded(t.radius_md)
            .cursor_pointer()
            .hover(move |d| d.bg(hover))
            .child(self.cover(s, side, t.radius_sm, t, cx))
            .child(Self::two(t, s.name.clone(), Self::what(s)))
            .on_click(cx.listener(move |this, _, _, cx| this.open(open.clone(), cx)))
    }

    /// One song. `n`: its number in the list.
    #[allow(clippy::too_many_arguments)]
    fn song(&self, id: String, s: &Track, n: Option<usize>, album: bool, sounds: Option<&Now>, t: &Tokens, play: impl Fn(&mut Self, &mut Context<Self>) + 'static, cx: &mut Context<Self>) -> AnyElement {
        let this_one = sounds.and_then(|n| n.track.as_ref()).is_some_and(|x| x.uri == s.uri);
        let on = this_one && sounds.is_some_and(|n| n.on);
        let menu = s.clone();
        let hover = t.surface_hover;
        let number = n.map(|n| {
            let what = if on { Icon::new(IconName::Volume2).size(t.icon_sm).color(t.accent).into_any_element() } else { div().text_size(t.text_sm).text_color(t.text_faint).child((n + 1).to_string()).into_any_element() };
            div().flex_none().w(t.space_6).flex().justify_end().child(what)
        });
        tap(SharedString::from(id))
            .w_full()
            .flex()
            .items_center()
            .gap(t.space_3)
            .px(t.space_2)
            .py(t.space_1_5)
            .rounded(t.radius_md)
            .cursor_pointer()
            .when(this_one, |d| d.bg(t.accent_soft))
            .when(!this_one, |d| d.hover(move |d| d.bg(hover)))
            .children(number)
            .child(covers::cover(&self.music, &Pic::Web(s.cover.clone()), t.control_lg, t.radius_sm, t, self.scale, cx))
            .child(Self::two(t, s.name.clone(), s.artist.clone()))
            .when(album, |d| d.child(div().w(px(230.)).flex_none().truncate().text_size(t.text_sm).text_color(t.text_muted).child(s.album.clone())))
            .child(div().flex_none().text_size(t.text_sm).text_color(t.text_muted).child(clock(s.ms)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                    let (kind, at) = (MenuKind::Music(MusicMenu::Song(Box::new(menu.clone()))), ev.position);
                    this.with_app(cx, move |a, cx| a.open_menu(kind, at, cx));
                }),
            )
            .on_click(cx.listener(move |this, _, _, cx| if this_one { this.music.update(cx, |m, cx| m.toggle(cx)) } else { play(this, cx) }))
            .into_any_element()
    }

    fn heading(t: &Tokens, text: String) -> gpui::Div {
        div().text_size(t.text_xl).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(text)
    }

    fn waiting(t: &Tokens) -> AnyElement {
        div()
            .py(t.space_6)
            .flex()
            .items_center()
            .gap(t.space_2)
            .text_color(t.text_muted)
            .child(Icon::new(IconName::LoaderCircle).size(t.icon_md).color(t.text_muted).spin(true))
            .child(tr!("music-looking"))
            .into_any_element()
    }

    fn failed(t: &Tokens, e: &Error, again: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> AnyElement {
        div()
            .py(t.space_6)
            .flex()
            .items_center()
            .gap(t.space_3)
            .text_color(t.text_muted)
            .child(e.message())
            .child(Button::new("music-again", tr!("common-retry")).outline().sm().on_click(again))
            .into_any_element()
    }

    /// Rows of what fits.
    fn rows(all: Vec<AnyElement>, columns: usize, t: &Tokens) -> gpui::Div {
        let mut out = div().mx(-t.space_2).flex().flex_col();
        let mut all = all.into_iter().peekable();
        while all.peek().is_some() {
            out = out.child(div().w_full().flex().children(all.by_ref().take(columns).collect::<Vec<_>>()));
        }
        out
    }

    // -- the three parts --------------------------------------------------------------------------

    fn home_el(&self, width: Pixels, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let (lists, recent) = match self.home.as_ref().map(|h| &h.0) {
            Some(Load::Ready(h)) => h,
            Some(Load::Failed(e)) => return Self::failed(t, e, cx.listener(|this, _, _, cx| this.read_tab(cx))),
            _ => return Self::waiting(t),
        };
        let wide = if width > px(720.) { 3 } else { 2 };
        let side = px(46.);
        let mut tiles: Vec<Shelf> = vec![Self::liked_shelf(None)];
        tiles.extend(lists.iter().take(wide * 2 - 1).cloned());
        let mut top = div().w_full().flex().flex_col().gap(t.space_2_5);
        for (r, row) in tiles.chunks(wide).enumerate() {
            let mut line = div().w_full().flex().gap(t.space_2_5);
            for i in 0..wide {
                let Some(s) = row.get(i) else {
                    line = line.child(div().flex_1().min_w_0());
                    continue;
                };
                let (open, hover) = (s.clone(), t.surface_hover);
                line = line.child(
                    tap(SharedString::from(format!("mu-tile-{}", r * wide + i)))
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(t.space_3)
                        .p(t.space_1_5)
                        .pr(t.space_3)
                        .rounded(t.radius_md)
                        .bg(t.surface)
                        .border_1()
                        .border_color(t.border_subtle)
                        .cursor_pointer()
                        .hover(move |d| d.bg(hover))
                        .child(self.cover(s, side, t.radius_sm, t, cx))
                        .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::MEDIUM).text_color(t.text_strong).child(s.name.clone()))
                        .on_click(cx.listener(move |this, _, _, cx| this.open(open.clone(), cx))),
                );
            }
            top = top.child(line);
        }
        let columns = ((width / px(178.)) as usize).clamp(2, 6);
        let each = ((width + t.space_2 * 2.) / columns as f32 - t.space_2 * 2.).floor();
        let mut out = div().w_full().flex().flex_col().gap(t.space_6).child(top);
        if !lists.is_empty() {
            let grid = lists.iter().take(columns).enumerate().map(|(i, s)| self.item(format!("mu-l-{i}"), s, each, t, cx)).collect();
            let head = div().w_full().flex().items_center().justify_between().child(Self::heading(t, tr!("music-your-lists"))).child(
                Button::new("mu-all", tr!("music-see-all")).ghost().sm().on_click(cx.listener(|this, _, window, cx| this.set_tab(Tab::Library, window, cx))),
            );
            out = out.child(div().w_full().flex().flex_col().gap(t.space_2).child(head).child(Self::rows(grid, columns, t)));
        }
        if !recent.is_empty() {
            let sounds = self.music.read(cx).song_now();
            let songs = recent
                .iter()
                .take(12)
                .enumerate()
                .map(|(i, s)| {
                    self.song(format!("mu-r-{i}"), s, None, width > px(720.), sounds.as_ref(), t, move |this, cx| {
                        if let Some((Load::Ready((_, recent)), _)) = &this.home {
                            let recent = recent.clone();
                            this.music.update(cx, |m, cx| m.play_songs(&recent, i, cx));
                        }
                    }, cx)
                })
                .collect::<Vec<_>>();
            out = out.child(div().w_full().flex().flex_col().gap(t.space_2).child(Self::heading(t, tr!("music-recent"))).child(div().mx(-t.space_2).flex().flex_col().children(songs)));
        }
        out.into_any_element()
    }

    fn search_el(&self, width: Pixels, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut out = div().w_full().flex().flex_col().gap(t.space_5).child(self.query.clone());
        let f = match self.found.as_ref().map(|f| &f.1) {
            None => return out.into_any_element(),
            Some(Load::Waiting) => return out.child(Self::waiting(t)).into_any_element(),
            Some(Load::Failed(e)) => return out.child(Self::failed(t, e, cx.listener(|this, _, _, cx| this.search(Duration::ZERO, cx)))).into_any_element(),
            Some(Load::Ready(f)) => f,
        };
        if *f == Found::default() {
            return out.child(fade_in(div().text_color(t.text_muted).child(tr!("music-nothing-found")), "mu-none", t)).into_any_element();
        }
        let sounds = self.music.read(cx).song_now();
        let group = |title: String, rows: Vec<AnyElement>| (!rows.is_empty()).then(|| div().w_full().flex().flex_col().gap(t.space_2).child(Self::heading(t, title)).child(div().mx(-t.space_2).flex().flex_col().children(rows)));
        let songs = f
            .tracks
            .iter()
            .enumerate()
            .map(|(i, s)| {
                self.song(format!("mu-f-{i}"), s, None, false, sounds.as_ref(), t, move |this, cx| {
                    if let Some((_, Load::Ready(f))) = &this.found {
                        let songs = f.tracks.clone();
                        this.music.update(cx, |m, cx| m.play_songs(&songs, i, cx));
                    }
                }, cx)
            })
            .collect();
        let side = px(46.);
        let shelves = |what: &str, all: &[Shelf], cx: &mut Context<Self>| all.iter().take(4).enumerate().map(|(i, s)| self.line(format!("mu-{what}-{i}"), s, side, t, cx).into_any_element()).collect::<Vec<_>>();
        let (artists, albums, lists) = (shelves("fa", &f.artists, cx), shelves("fb", &f.albums, cx), shelves("fl", &f.lists, cx));
        let right = div().flex_1().min_w_0().flex().flex_col().gap(t.space_5).children(group(tr!("music-artists"), artists)).children(group(tr!("music-albums"), albums)).children(group(tr!("music-lists"), lists));
        let left = div().min_w_0().flex_1().children(group(tr!("music-songs"), songs));
        out = out.child(if width > px(720.) {
            div().w_full().flex().items_start().gap(t.space_8).child(left.flex_grow(1.5)).child(right)
        } else {
            div().w_full().flex().flex_col().gap(t.space_5).child(left).child(right)
        });
        out.into_any_element()
    }

    fn library_el(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let m = match &self.mine {
            Some(Load::Ready(m)) => m,
            Some(Load::Failed(e)) => return Self::failed(t, e, cx.listener(|this, _, _, cx| this.read_tab(cx))),
            _ => return Self::waiting(t),
        };
        let all: Vec<Shelf> = std::iter::once(Self::liked_shelf(m.liked)).chain(m.lists.iter().cloned()).chain(m.albums.iter().cloned()).chain(m.artists.iter().cloned()).collect();
        let mut col = div().mx(-t.space_2).flex().flex_col();
        for (i, s) in all.iter().enumerate() {
            let play = s.clone();
            let mut row = self.line(format!("mu-m-{i}"), s, px(44.), t, cx);
            if s.kind != Kind::Artist {
                row = row.child(IconButton::new(SharedString::from(format!("mu-mp-{i}")), IconName::Play).sm().tooltip(tr!("music-play")).on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.music.update(cx, |m, cx| m.play_shelf(&play, cx));
                })));
            }
            col = col.child(row);
        }
        col.into_any_element()
    }

    // -- inside -----------------------------------------------------------------------------------

    fn spotify_link(uri: &str, t: &Tokens) -> AnyElement {
        let Some(url) = folio_music::open_url(uri).or_else(|| uri.is_empty().then(|| "https://open.spotify.com/collection/tracks".to_string())) else { return div().into_any_element() };
        tap("mu-spotify")
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space_1)
            .text_size(t.text_sm)
            .text_color(t.text_muted)
            .cursor_pointer()
            .hover({
                let c = t.text_strong;
                move |s| s.text_color(c)
            })
            .child("Spotify")
            .child(Icon::new(IconName::ExternalLink).size(t.icon_sm).color(t.text_muted))
            .on_click(move |_, _, cx| crate::kinds::open_url(cx, &url))
            .into_any_element()
    }

    fn back_el(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let before = match self.back.last() {
            Some(Place::Shelf(i)) => i.shelf.name.clone(),
            _ => tr!("music-title"),
        };
        let strong = t.text_strong;
        tap("mu-back")
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space_1)
            .text_size(t.text_sm)
            .text_color(t.text_muted)
            .cursor_pointer()
            .hover(move |s| s.text_color(strong))
            .child(Icon::new(IconName::ChevronLeft).size(t.icon_sm).color(t.text_muted))
            .child(before)
            .on_click(cx.listener(|this, _, _, cx| this.go_back(cx)))
            .into_any_element()
    }

    fn shelf_head(&self, i: &Inside, width: Pixels, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let s = &i.shelf;
        let small = width < px(620.);
        let side = if small { px(96.) } else { px(168.) };
        let total: i64 = i.songs.iter().map(|s| s.ms).sum();
        let count = if s.kind == Kind::Artist { None } else { s.count.or_else(|| i.next.is_none().then_some(i.songs.len() as u32)) };
        let facts = [
            Some(s.by.clone()).filter(|b| !b.is_empty()),
            Some(s.year.clone()).filter(|y| !y.is_empty()),
            count.map(|n| tr!("music-songs-n", n = n)),
            (i.next.is_none() && total > 0).then(|| {
                let m = total / 60_000;
                if m >= 60 { tr!("music-hours", h = m / 60, m = m % 60) } else { tr!("music-minutes", m = m.max(1)) }
            }),
        ];
        let facts = facts.into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let kind = match s.kind {
            Kind::List | Kind::Liked => tr!("music-list"),
            Kind::Album => tr!("music-album"),
            Kind::Artist => tr!("music-artist"),
        };
        let title = div().w_full().font_family(t.title_family()).text_size(if small { t.text_h2 * 1.2 } else { t.text_title }).line_height(gpui::relative(t.line_tight)).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).line_clamp(2).child(s.name.clone());
        let m = self.music.read(cx);
        let shuffle = m.song_now().is_some_and(|n| n.shuffle);
        let (play, music) = (s.clone(), self.music.clone());
        let bar = div()
            .w_full()
            .flex()
            .items_center()
            .gap(t.space_3)
            .when(s.kind != Kind::Artist, |d| {
                let m2 = music.clone();
                d.child(play_button("mu-shelf-play", false, px(46.), t, move |_, _, cx| music.update(cx, |m, cx| m.play_shelf(&play, cx))))
                    .child(IconButton::new("mu-shelf-shuffle", IconName::Shuffle).selected(shuffle).tooltip(tr!("music-shuffle")).on_click(move |_, _, cx| m2.update(cx, |m, cx| m.set_shuffle(!shuffle, cx))))
            })
            .child(div().flex_1())
            .child(Self::spotify_link(&s.uri, t));
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(t.space_4)
            .pb(t.space_3)
            .child(div().flex().child(self.back_el(t, cx)))
            .child(
                div().w_full().flex().items_end().gap(t.space_6).child(self.cover(s, side, t.radius_md, t, cx)).child(
                    div().flex_1().min_w_0().flex().flex_col().gap(t.space_1_5).child(div().text_size(t.text_sm).text_color(t.text_muted).child(kind)).child(title).child(div().text_size(t.text_sm).text_color(t.text_muted).child(facts)),
                ),
            )
            .child(bar)
            .into_any_element()
    }

    /// One of the list: the head, a song, or the end.
    fn shelf_row(&mut self, ix: usize, width: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx).clone();
        let inset = |e: AnyElement| div().w_full().flex().justify_center().child(div().w(width).child(e)).into_any_element();
        let Place::Shelf(i) = &self.place else { return div().into_any_element() };
        if ix == 0 {
            return inset(div().pt(t.space_6).child(self.shelf_head(i, width, &t, cx)).into_any_element());
        }
        if let Some(s) = i.songs.get(ix - 1) {
            let sounds = self.music.read(cx).song_now();
            let album = i.shelf.kind != Kind::Album && width > px(720.);
            return inset(self.song(format!("mu-s-{ix}"), s, Some(ix - 1), album, sounds.as_ref(), &t, move |this, cx| {
                if let Place::Shelf(i) = &this.place {
                    let (shelf, songs) = (i.shelf.clone(), i.songs.clone());
                    this.music.update(cx, |m, cx| m.play_from(&shelf, &songs, ix - 1, cx));
                }
            }, cx));
        }
        // The end, when it is seen: the next ones.
        let el = if i.shelf.kind == Kind::Artist && !i.albums.is_empty() {
            let columns = ((width / px(178.)) as usize).clamp(2, 6);
            let each = ((width + t.space_2 * 2.) / columns as f32 - t.space_2 * 2.).floor();
            // (whose they are is already said above)
            let all = i.albums.iter().enumerate().map(|(n, s)| self.item(format!("mu-a-{n}"), &Shelf { by: s.year.clone(), ..s.clone() }, each, &t, cx)).collect();
            Self::rows(all, columns, &t).into_any_element()
        } else if let Some(e) = &i.failed {
            Self::failed(&t, e, cx.listener(|this, _, _, cx| this.read_more(cx)))
        } else if i.next.is_some() {
            if !i.reading {
                let me = cx.weak_entity();
                cx.defer(move |cx| {
                    me.update(cx, |this, cx| this.read_more(cx)).ok();
                });
            }
            Self::waiting(&t)
        } else if i.songs.is_empty() {
            div().py(t.space_6).text_color(t.text_muted).child(tr!("music-empty")).into_any_element()
        } else {
            div().into_any_element()
        };
        inset(div().pb(t.space_10).child(el).into_any_element())
    }

    // -- the big player ---------------------------------------------------------------------------

    fn words_el(&mut self, n: &Now, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let on = self.music.read(cx).prefs.lyrics;
        let note = |s: String| div().pt(t.space_8).text_color(t.text_muted).child(s).into_any_element();
        if !on {
            return div()
                .pt(t.space_8)
                .flex()
                .flex_col()
                .items_start()
                .gap(t.space_3)
                .text_color(t.text_muted)
                .child(tr!("music-words-off"))
                .child(Button::new("mu-words-on", tr!("music-words-show")).outline().sm().on_click(cx.listener(|this, _, _, cx| {
                    this.music.update(cx, |m, cx| {
                        m.change(|p| p.lyrics = true, cx);
                        m.want_words(cx);
                    });
                })))
                .into_any_element();
        }
        let l = match self.music.read(cx).words.as_ref().map(|w| w.1.clone()) {
            Some(Load::Ready(Some(l))) => l,
            Some(Load::Ready(None)) => return note(tr!("music-words-none")),
            Some(Load::Failed(e)) => return note(e.message()),
            _ => return Self::waiting(t),
        };
        let at = l.timed.then(|| l.line_at(n.at_ms)).flatten();
        // The line of now, a third down; not while the person looks at another part.
        if let Some(i) = at.filter(|_| self.hands.is_none_or(|h| h.elapsed() > Duration::from_secs(4)))
            && let Some(b) = self.words.bounds_for_item(i)
        {
            let v = self.words.bounds();
            let most = f32::from(self.words.max_offset().y);
            let want = (f32::from(b.top() - v.top()) - f32::from(v.size.height) * 0.33).clamp(0., most.max(0.));
            let y = glided("mu-words-at", t, want, t.motion_slower, 0., window, cx);
            self.words.set_offset(gpui::point(px(0.), px(-y)));
        }
        let mut col = div().id("mu-words").flex_1().min_h_0().w_full().overflow_y_scroll().track_scroll(&self.words).flex().flex_col().pt(t.space_4).on_scroll(cx.listener(|this, _, _, _| this.hands = Some(Instant::now())));
        for (i, line) in l.lines.iter().enumerate() {
            let (now, ms) = (at == Some(i), line.ms);
            let color = if !l.timed { t.text } else if now { t.text_strong } else if at.is_some_and(|a| i < a) { t.text_faint } else { t.text_muted };
            let color = folio_ui::motion::fade_color(SharedString::from(format!("mu-wc-{i}")), t, color, window, cx);
            let el = tap(SharedString::from(format!("mu-w-{i}")))
                .flex_none()
                .w_full()
                .py(t.space_1_5)
                .text_size(if l.timed { t.text_h2 } else { t.text_xl })
                .line_height(gpui::relative(1.3))
                .font_weight(if l.timed { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                .text_color(color)
                .child(if line.text.is_empty() { "♪".to_string() } else { line.text.clone() });
            col = col.child(if l.timed {
                let m = self.music.clone();
                el.cursor_pointer().on_click(move |_, _, cx| m.update(cx, |m, cx| m.seek(ms, cx)))
            } else {
                el
            });
        }
        col.child(div().flex_none().py(t.space_5).text_size(t.text_xs).text_color(t.text_faint).child(tr!("music-words-from"))).into_any_element()
    }

    fn queue_el(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let q = match &self.music.read(cx).queue {
            Load::Ready(q) => q.clone(),
            Load::Failed(e) => return div().pt(t.space_8).text_color(t.text_muted).child(e.message()).into_any_element(),
            Load::Waiting => return Self::waiting(t),
        };
        if q.is_empty() {
            return div().pt(t.space_8).text_color(t.text_muted).child(tr!("music-queue-empty")).into_any_element();
        }
        let rows = q
            .iter()
            .enumerate()
            .map(|(i, s)| {
                self.song(format!("mu-q-{i}"), s, None, false, None, t, move |this, cx| {
                    let Some(q) = this.music.read(cx).queue.ready().cloned() else { return };
                    this.music.update(cx, |m, cx| m.play_songs(&q, i, cx));
                }, cx)
            })
            .collect::<Vec<_>>();
        div()
            .id("mu-queue")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .pt(t.space_4)
            .flex()
            .flex_col()
            .child(div().flex_none().px(t.space_2).pb(t.space_2).text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_muted).child(tr!("music-up-next")))
            .children(rows.into_iter().map(|r| div().flex_none().w_full().child(r)))
            .into_any_element()
    }

    fn player_el(&mut self, width: Pixels, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(n) = self.music.read(cx).song_now() else {
            return div()
                .size_full()
                .p(t.space_6)
                .child(self.back_el(t, cx))
                .child(EmptyState::new(IconName::Music, tr!("music-silence")))
                .into_any_element();
        };
        let track = n.track.clone().unwrap_or_default();
        let one = width < px(820.);
        let h = window.viewport_size().height;
        // What is below it has to be seen too.
        let side = (if one { width - t.space_6 * 2. } else { width * 0.40 }).min(h - px(if one { 420. } else { 380. })).clamp(px(150.), px(420.));
        let m = self.music.clone();
        let small = side < px(260.);
        let liked = m.read(cx).likes(&track.uri);
        let (like_uri, shuffle) = (track.uri.clone(), n.shuffle);
        let (icon, tip, next) = repeat_icon(n.repeat);
        let act = |f: fn(&mut Music, &mut Context<Music>)| {
            let m = m.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| m.update(cx, |m, cx| f(m, cx))
        };
        let (m1, m2, m3, m4) = (m.clone(), m.clone(), m.clone(), m.clone());
        let volume = n.volume.map(|v| {
            let v = m.read(cx).slid(false).unwrap_or(u32::from(v));
            div()
                .flex()
                .items_center()
                .gap(t.space_2)
                .child(Icon::new(if v == 0 { IconName::VolumeX } else { IconName::Volume2 }).size(t.icon_md).color(t.text_muted))
                .child(div().w(px(100.)).child(Slider::new("mu-volume", 0, 100, v).on_change(move |v, _, cx| m4.update(cx, |m, cx| m.slide(false, v, cx)))))
        });
        let place = tap("mu-place")
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(t.space_1_5)
            .text_size(t.text_sm)
            .text_color(t.accent)
            .cursor_pointer()
            .tooltip(Tooltip::text(tr!("music-places")))
            .child(Icon::new(IconName::Speaker).size(t.icon_md).color(t.accent))
            .child(div().min_w_0().truncate().child(if m.read(cx).is_here() { tr!("music-this-device").into() } else { n.place.clone() }))
            .on_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                let ev = ev.clone();
                this.with_app(cx, move |a, cx| a.open_places(&ev, cx));
            }));
        let left = div()
            .flex_none()
            .w(if one { width - t.space_6 * 2. } else { side.max(px(300.)) })
            .flex()
            .flex_col()
            .gap(t.space_3)
            .child(covers::cover(&m, &n.pic, side, t.radius_lg, t, self.scale, cx))
            .child(
                div()
                    .w_full()
                    .pt(t.space_2)
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().w_full().truncate().text_size(if small { t.text_xl } else { t.text_h2 * 1.1 }).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(n.title.clone()))
                            .child(div().w_full().truncate().text_color(t.text_muted).child(n.by.clone())),
                    )
                    .child(
                        IconButton::new("mu-like", if liked { IconName::HeartFilled } else { IconName::Heart })
                            .selected(liked)
                            .tooltip(if liked { tr!("music-unlike") } else { tr!("music-like") })
                            .on_click(move |_, _, cx| m1.update(cx, |m, cx| m.like(&like_uri, !liked, cx))),
                    ),
            )
            .child(progress("mu-at", &m, &n, t, cx))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(IconButton::new("mu-shuffle", IconName::Shuffle).selected(shuffle).tooltip(tr!("music-shuffle")).on_click(move |_, _, cx| m2.update(cx, |m, cx| m.set_shuffle(!shuffle, cx))))
                    .child(IconButton::new("mu-prev", IconName::SkipBack).tooltip(tr!("music-previous")).on_click(act(|m, cx| m.skip(false, cx))))
                    .child(play_button("mu-play", n.on, px(52.), t, act(|m, cx| m.toggle(cx))))
                    .child(IconButton::new("mu-next", IconName::SkipForward).tooltip(tr!("music-next")).on_click(act(|m, cx| m.skip(true, cx))))
                    .child(IconButton::new("mu-repeat", icon).selected(n.repeat != folio_music::Repeat::Off).tooltip(tip).on_click(move |_, _, cx| m3.update(cx, |m, cx| m.set_repeat(next, cx)))),
            )
            .child(div().w_full().flex().items_center().gap(t.space_3).child(place).children(volume).child(Self::spotify_link(&track.uri, t)));
        let seg = Segmented::new("mu-pane", vec![(tr!("music-words").into(), None), (tr!("music-queue").into(), None)], usize::from(self.queue)).on_select({
            let me = cx.weak_entity();
            move |i, _, cx| {
                me.update(cx, |this, cx| {
                    this.queue = i == 1;
                    this.music.update(cx, |m, cx| {
                        m.want_queue(cx);
                        m.want_words(cx);
                    });
                    cx.notify();
                })
                .ok();
            }
        });
        let pane = if self.queue { self.queue_el(t, cx) } else { self.words_el(&n, t, window, cx) };
        let right = div().flex_1().min_w_0().min_h_0().when(!one, |d| d.h_full()).when(one, |d| d.h(px(420.))).flex().flex_col().child(div().flex_none().flex().child(seg)).child(pane);
        let tint = self.music.read(cx).tint(&n.pic, covers::pixels(side, self.scale)).unwrap_or(t.accent);
        let tint = folio_ui::motion::fade_color("mu-tint", t, mix(tint, t.bg_content, 0.30), window, cx);
        let bg = gpui::linear_gradient(115., gpui::linear_color_stop(tint, 0.), gpui::linear_color_stop(t.bg_content, 0.68));
        let body = if one {
            div().id("mu-player-scroll").flex_1().min_h_0().w_full().overflow_y_scroll().flex().flex_col().gap(t.space_6).child(left).child(right)
        } else {
            div().id("mu-player-row").flex_1().min_h_0().w_full().flex().gap(px(56.)).child(left).child(right)
        };
        div().size_full().bg(bg).px(if one { t.space_6 } else { t.space_10 }).py(t.space_6).flex().flex_col().gap(t.space_5).child(div().flex_none().flex().child(self.back_el(t, cx))).child(body).into_any_element()
    }
}

impl Render for MusicPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        self.scale = window.scale_factor();
        let phone = t.phone.is_some();
        let area = window.viewport_size().width - if phone { px(0.) } else { t.sidebar };
        let width = (area - (if phone { t.space_4 } else { t.space_8 }) * 2.).min(px(1080.));
        let account = self.music.read(cx).account;
        if account != Account::In {
            let (title, text) = match account {
                Account::Off => (tr!("music-title"), tr!("music-connect-text")),
                Account::Out => (tr!("music-title"), Error::SignedOut.message()),
                _ => return Self::waiting(&t),
            };
            let go = Button::new("mu-connect", tr!("music-connect")).primary().on_click(cx.listener(|this, _, _, cx| this.with_app(cx, |a, cx| a.show_music_settings(cx))));
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(fade_in(div().flex().flex_col().items_center().gap(t.space_4).child(EmptyState::new(IconName::Music, title).description(text)).child(go), "mu-off", &t))
                .into_any_element();
        }
        let key = replay_id("mu-in", self.epoch);
        match &self.place {
            Place::Player => {
                let el = self.player_el(area, &t, window, cx);
                slide_in(div().size_full().child(el), key, &t, Edge::Bottom, px(14.), t.motion_base).into_any_element()
            }
            Place::Shelf(i) => {
                let weak = cx.weak_entity();
                let rows = list(i.list.clone(), move |ix, _, cx| match weak.upgrade() {
                    Some(v) => v.update(cx, |v, cx| v.shelf_row(ix, width, cx)),
                    None => div().into_any_element(),
                })
                .size_full();
                let tint = self.music.read(cx).tint(&Pic::Web(i.shelf.cover.clone()), covers::pixels(if width < px(620.) { px(96.) } else { px(168.) }, self.scale)).unwrap_or(t.accent);
                let bg = gpui::linear_gradient(180., gpui::linear_color_stop(mix(tint, t.bg_content, 0.24), 0.), gpui::linear_color_stop(t.bg_content, 0.42));
                slide_in(div().size_full().bg(bg).child(rows), key, &t, Edge::Right, px(18.), t.motion_base).into_any_element()
            }
            Place::Tabs => {
                let tabs = [Tab::Home, Tab::Search, Tab::Library];
                let names = [tr!("music-home"), tr!("music-search"), tr!("music-library")];
                let me = cx.weak_entity();
                let seg = Segmented::new("mu-tabs", names.into_iter().map(|n| (n.into(), None)).collect(), tabs.iter().position(|x| *x == self.tab).unwrap_or(0)).on_select(move |i, window, cx| {
                    me.update(cx, |this, cx| this.set_tab(tabs[i], window, cx)).ok();
                });
                let title = div().flex_1().min_w_0().when(!phone, |d| d.child(div().font_family(t.title_family()).text_size(t.text_h2 * 1.3).font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child(tr!("music-title"))));
                let body = match self.tab {
                    Tab::Home => self.home_el(width, &t, cx),
                    Tab::Search => self.search_el(width, &t, cx),
                    Tab::Library => self.library_el(&t, cx),
                };
                let id = SharedString::from(format!("mu-scroll-{}", self.tab as usize));
                div()
                    .id(id)
                    .size_full()
                    .overflow_y_scroll()
                    .child(
                        div().w_full().flex().justify_center().child(
                            div()
                                .w(width)
                                .py(t.space_6)
                                .flex()
                                .flex_col()
                                .gap(t.space_5)
                                .child(div().w_full().flex().flex_wrap().items_center().gap(t.space_3).child(title).child(seg))
                                .child(stagger(div().w_full().child(body), key, &t, 0, Duration::ZERO, t.motion_base)),
                        ),
                    )
                    .into_any_element()
            }
        }
    }
}
