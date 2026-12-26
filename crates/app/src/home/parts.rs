//! What Home is made of: its parts, which of them are shown and in what order («Personalizar Inicio»),
//! and those that do not come shown: favourites, main pages, search, clock, how the notebook is, what is
//! new and the tip of the day. The others are drawn in `home.rs`.

use folio_ui::motion::{Edge, slide_in};
use folio_ui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, FontWeight, IntoElement, ParentElement, Render, SharedString, Styled, Window, div, prelude::*};
use serde_json::{Value, json};

use super::{HomeEvent, HomeView, title_or_untitled};
use crate::clock::{Clock, long_date, relative as relative_time};
use crate::home_hero::tabbable;
use crate::prefs::PrefsGlobal;

/// How many «Páginas principales» fit.
pub const MOST_ROOTS: usize = 8;
const TIPS: i64 = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HomePart {
    Today,
    Next,
    Writing,
    Calendar,
    Capture,
    Favorites,
    Roots,
    Search,
    Clock,
    Notebook,
    News,
    Tip,
    Shortcuts,
    Quill,
    Music,
    Cloud,
    Repeats,
    Bookmarks,
    Databases,
    Activity,
    Links,
    Weather,
}

impl HomePart {
    pub const ALL: [Self; 22] = [
        Self::Today, Self::Next, Self::Calendar, Self::Capture, Self::Writing, Self::Favorites, Self::Roots, Self::Search, Self::Clock, Self::Notebook, Self::News, Self::Tip,
        Self::Shortcuts, Self::Quill, Self::Music, Self::Cloud, Self::Repeats, Self::Bookmarks, Self::Databases, Self::Activity, Self::Links, Self::Weather,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Today => "today",
            Self::Next => "next",
            Self::Writing => "writing",
            Self::Calendar => "calendar",
            Self::Capture => "capture",
            Self::Favorites => "favorites",
            Self::Roots => "roots",
            Self::Search => "search",
            Self::Clock => "clock",
            Self::Notebook => "notebook",
            Self::News => "news",
            Self::Tip => "tip",
            Self::Shortcuts => "shortcuts",
            Self::Quill => "quill",
            Self::Music => "music",
            Self::Cloud => "cloud",
            Self::Repeats => "repeats",
            Self::Bookmarks => "bookmarks",
            Self::Databases => "databases",
            Self::Activity => "activity",
            Self::Links => "links",
            Self::Weather => "weather",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Today => folio_i18n::tr_static!("common-today"),
            Self::Next => folio_i18n::tr_static!("shell-home-next-days"),
            Self::Writing => folio_i18n::tr_static!("shell-home-keep-writing"),
            Self::Calendar => folio_i18n::tr_static!("shell-home-part-calendar"),
            Self::Capture => folio_i18n::tr_static!("shell-home-quick-capture"),
            Self::Favorites => folio_i18n::tr_static!("shell-home-part-favorites"),
            Self::Roots => folio_i18n::tr_static!("shell-home-part-roots"),
            Self::Search => folio_i18n::tr_static!("shell-home-part-search"),
            Self::Clock => folio_i18n::tr_static!("shell-home-part-clock"),
            Self::Notebook => folio_i18n::tr_static!("shell-home-part-notebook"),
            Self::News => folio_i18n::tr_static!("shell-home-part-news"),
            Self::Tip => folio_i18n::tr_static!("shell-home-part-tip"),
            Self::Shortcuts => folio_i18n::tr_static!("shell-home-part-shortcuts"),
            Self::Quill => "Quill",
            Self::Music => folio_i18n::tr_static!("shell-home-part-music"),
            Self::Cloud => "Folio Cloud",
            Self::Repeats => folio_i18n::tr_static!("shell-home-part-repeats"),
            Self::Bookmarks => folio_i18n::tr_static!("shell-home-part-bookmarks"),
            Self::Databases => folio_i18n::tr_static!("shell-home-part-databases"),
            Self::Activity => folio_i18n::tr_static!("shell-home-part-activity"),
            Self::Links => folio_i18n::tr_static!("shell-home-part-links"),
            Self::Weather => folio_i18n::tr_static!("shell-home-part-weather"),
        }
    }

    /// In the narrow column, at the right.
    pub fn at_side(self) -> bool {
        !matches!(self, Self::Today | Self::Next | Self::Writing | Self::Roots | Self::News)
    }

    /// Last in its column, it takes the whole width under both.
    fn wide(self) -> bool {
        matches!(self, Self::Writing | Self::Roots | Self::News)
    }
}

/// The parts shown, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HomeParts(pub Vec<HomePart>);

impl Default for HomeParts {
    fn default() -> Self {
        use HomePart::*;
        Self(vec![Today, Next, Calendar, Capture, Writing])
    }
}

impl HomeParts {
    pub fn to_json(&self) -> Value {
        json!(self.0.iter().map(|p| p.key()).collect::<Vec<_>>())
    }

    /// Lenient: what is not known, or twice, is left out. An empty list is a choice.
    pub fn from_json(v: &Value) -> Self {
        let Some(keys) = v.as_array() else { return Self::default() };
        let mut out: Vec<HomePart> = Vec::new();
        for p in keys.iter().filter_map(|k| HomePart::ALL.into_iter().find(|p| k.as_str() == Some(p.key()))) {
            if !out.contains(&p) {
                out.push(p);
            }
        }
        Self(out)
    }

    pub fn current(cx: &gpui::App) -> Self {
        cx.try_global::<PrefsGlobal>().map(|g| g.0.home_parts.clone()).unwrap_or_default()
    }

    fn toggle(&mut self, p: HomePart) {
        match self.0.iter().position(|x| *x == p) {
            Some(i) => drop(self.0.remove(i)),
            None => self.0.push(p),
        }
    }

    /// One place up among those of its column.
    fn up(&mut self, p: HomePart) {
        let Some(i) = self.0.iter().position(|x| *x == p) else { return };
        if let Some(j) = self.0[..i].iter().rposition(|x| x.at_side() == p.at_side()) {
            self.0.remove(i);
            self.0.insert(j, p);
        }
    }

    /// Dropped on `on`: it takes its place (after it when it comes from above). Each stays in its column.
    fn place(&mut self, p: HomePart, on: HomePart) {
        if p == on || p.at_side() != on.at_side() {
            return;
        }
        let at = |v: &[HomePart], x| v.iter().position(|y| *y == x);
        let (Some(i), Some(j)) = (at(&self.0, p), at(&self.0, on)) else { return };
        self.0.remove(i);
        self.0.insert(j, p);
    }

    /// Those of the big column, those of the narrow one, and those under both.
    pub(super) fn columns(&self) -> (Vec<HomePart>, Vec<HomePart>, Vec<HomePart>) {
        let (side, mut main): (Vec<_>, Vec<_>) = self.0.iter().copied().partition(|p: &HomePart| p.at_side());
        let cut = main.iter().rposition(|p| !p.wide()).map_or(0, |i| i + 1);
        // With nothing else beside the narrow column, they fill the big one.
        let under = if cut == 0 && !side.is_empty() { Vec::new() } else { main.split_off(cut) };
        (main, side, under)
    }
}

/// A page to go to.
#[derive(Clone, Debug)]
pub struct Leaf {
    pub id: String,
    pub title: SharedString,
    pub emoji: Option<SharedString>,
    pub folder: bool,
}

/// What the app knows and the loader of Home does not.
#[derive(Clone, Debug, Default)]
pub struct Shelf {
    pub favorites: Vec<Leaf>,
    pub roots: Vec<Leaf>,
    pub name: SharedString,
    pub encrypted: bool,
    pub synced: bool,
    pub last_backup: Option<i64>,
    pub cloud: super::more::CloudShelf,
    /// Quill is on.
    pub quill: bool,
}

/// A part on its way to another place.
#[derive(Clone)]
struct Carried(HomePart);

impl Render for Carried {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        div()
            .h(t.control_lg)
            .px(t.space_3)
            .flex()
            .items_center()
            .gap(t.space_2)
            .rounded(t.radius_md)
            .bg(t.surface_raised)
            .border_1()
            .border_color(t.accent_border)
            .shadow(t.shadow_raised())
            .text_color(t.text_strong)
            .child(Icon::new(IconName::GripVertical).size(t.icon_md).color(t.accent))
            .child(self.0.label())
    }
}

impl HomeView {
    pub fn set_shelf(&mut self, shelf: Shelf, cx: &mut Context<Self>) {
        self.shelf = shelf;
        cx.notify();
    }

    /// «Personalizar Inicio», in place of Home until «Hecho».
    pub fn arrange(&mut self, on: bool, cx: &mut Context<Self>) {
        self.arranging = on;
        self.epoch += 1;
        self.scroll.set_offset(Default::default());
        cx.notify();
    }

    pub(crate) fn is_arranging(&self) -> bool {
        self.arranging
    }

    fn change_parts(&mut self, f: impl FnOnce(&mut HomeParts), cx: &mut Context<Self>) {
        let mut p = HomeParts::current(cx);
        let before = p.clone();
        f(&mut p);
        if p != before {
            cx.emit(HomeEvent::Parts(p));
            cx.notify();
        }
    }

    // -- arranging -------------------------------------------------------------------------------

    fn part_card(&self, p: HomePart, first: bool, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let (accent, soft) = (t.accent, t.accent_soft);
        let key = p.key();
        let el = div()
            .id(SharedString::from(format!("home-part-{key}")))
            .w_full()
            .min_h(t.control_lg + t.space_4)
            .px(t.space_3)
            .flex()
            .items_center()
            .gap(t.space_2)
            .rounded(t.radius_lg)
            .border_1()
            .border_color(t.border)
            .bg(t.surface)
            .hover(|s| s.bg(t.surface_hover))
            .cursor_grab()
            .on_drag(Carried(p), |c, _, _, cx| cx.new(|_| c.clone()))
            .can_drop(move |v, _, _| v.downcast_ref::<Carried>().is_some_and(|c| c.0.at_side() == p.at_side()))
            .drag_over::<Carried>(move |s, _, _, _| s.bg(soft).border_color(accent))
            .on_drop(cx.listener(move |this, c: &Carried, _, cx| {
                let c = c.0;
                this.change_parts(|v| v.place(c, p), cx)
            }))
            .child(Icon::new(IconName::GripVertical).size(t.icon_md).color(t.text_faint))
            .child(div().flex_1().min_w_0().truncate().font_family(t.title_family()).font_weight(FontWeight::SEMIBOLD).text_size(t.text_brand).text_color(t.text_strong).child(p.label()))
            .child(
                IconButton::new(SharedString::from(format!("home-part-up-{key}")), IconName::ArrowUp)
                    .tooltip(folio_i18n::tr!("shell-home-part-up"))
                    .disabled(first)
                    .on_click(cx.listener(move |this, _, _, cx| this.change_parts(|v| v.up(p), cx))),
            )
            .child(
                IconButton::new(SharedString::from(format!("home-part-off-{key}")), IconName::EyeOff)
                    .tooltip(folio_i18n::tr!("shell-home-part-remove"))
                    .on_click(cx.listener(move |this, _, _, cx| this.change_parts(|v| v.toggle(p), cx))),
            );
        slide_in(el, SharedString::from(format!("home-part-in-{key}-{}", self.epoch)), t, Edge::Top, t.space_1_5, t.motion_slow).into_any_element()
    }

    pub(super) fn arranger(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let parts = HomeParts::current(cx);
        let (side, main): (Vec<_>, Vec<_>) = parts.0.iter().copied().partition(|p: &HomePart| p.at_side());
        let column = |list: Vec<HomePart>, cx: &mut Context<Self>| {
            let mut c = div().min_w_0().flex().flex_col().gap(t.space_2);
            for (i, p) in list.into_iter().enumerate() {
                c = c.child(self.part_card(p, i == 0, t, cx));
            }
            c
        };
        let (main, side) = (column(main, cx), column(side, cx));
        let columns = if self.narrow {
            div().flex().flex_col().gap(t.space_4).child(main).child(side)
        } else {
            div().flex().items_start().gap(t.space_6).child(main.flex_1()).child(side.w(t.sidebar_width + t.space_10).flex_none())
        };
        let head = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(t.space_2)
            .child(div().flex_1().font_family(t.title_family()).font_weight(FontWeight::SEMIBOLD).text_size(t.text_title).text_color(t.text_strong).child(folio_i18n::tr!("shell-home-arrange")))
            .child(
                Button::new("home-parts-reset", folio_i18n::tr!("shell-home-arrange-reset"))
                    .ghost()
                    .disabled(parts == HomeParts::default())
                    .on_click(cx.listener(|this, _, _, cx| this.change_parts(|p| *p = HomeParts::default(), cx))),
            )
            .child(Button::new("home-parts-done", folio_i18n::tr!("common-done")).primary().on_click(cx.listener(|this, _, _, cx| this.arrange(false, cx))));
        let off: Vec<HomePart> = HomePart::ALL.into_iter().filter(|p| !parts.0.contains(p)).collect();
        let add = if off.is_empty() {
            div().text_color(t.text_muted).child(folio_i18n::tr!("shell-home-arrange-all"))
        } else {
            div().flex().flex_wrap().gap(t.space_2).children(off.into_iter().map(|p| {
                Button::new(SharedString::from(format!("home-part-on-{}", p.key())), p.label())
                    .outline()
                    .icon(IconName::Plus)
                    .on_click(cx.listener(move |this, _, _, cx| this.change_parts(|v| v.toggle(p), cx)))
            }))
        };
        div()
            .flex()
            .flex_col()
            .gap(t.space_5)
            .child(head)
            .child(columns)
            .child(self.look_options(parts.0.contains(&HomePart::Clock), t, cx))
            .child(div().flex().flex_col().gap(t.space_2).child(div().text_size(t.text_meta).text_color(t.text_muted).child(folio_i18n::tr!("shell-home-arrange-add"))).child(add))
            .into_any_element()
    }

    // -- the parts that do not come shown ----------------------------------------------------------

    /// `None`: it has nothing to say.
    pub(super) fn part_extra(&mut self, p: HomePart, t: &Tokens, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let col = || div().flex().flex_col().gap(t.space_1);
        Some(match p {
            HomePart::Favorites => {
                let c = col().child(self.heading(p.label(), t));
                if self.shelf.favorites.is_empty() {
                    c.child(div().text_size(t.text_sm).text_color(t.text_muted).child(folio_i18n::tr!("shell-home-favorites-none"))).into_any_element()
                } else {
                    c.child(div().flex().flex_col().mx(-t.space_2_5).children(self.shelf.favorites.iter().map(|l| self.leaf(l, "fav", t, cx)).collect::<Vec<_>>())).into_any_element()
                }
            }
            HomePart::Roots => {
                if self.shelf.roots.is_empty() {
                    return None;
                }
                let chips = self.shelf.roots.iter().map(|l| div().border_1().border_color(t.border).rounded(t.radius_md).max_w_full().child(self.leaf(l, "root", t, cx))).collect::<Vec<_>>();
                col().gap(t.space_2).child(self.heading(p.label(), t)).child(div().flex().flex_wrap().gap(t.space_2).children(chips)).into_any_element()
            }
            HomePart::Search => {
                let el = folio_ui::tap("home-search")
                    .h(t.control_lg)
                    .w_full()
                    .px(t.space_3)
                    .flex()
                    .items_center()
                    .gap(t.space_2)
                    .rounded(t.radius_md)
                    .border_1()
                    .border_color(t.border_strong)
                    .bg(t.surface)
                    .cursor_pointer()
                    .text_color(t.text_muted)
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::app::OpenSearch), cx))
                    .child(Icon::new(IconName::Search).size(t.icon_md).color(t.text_muted))
                    .child(div().flex_1().min_w_0().truncate().child(folio_i18n::tr!("shell-home-search-notebook")))
                    .when(t.phone.is_none(), |d| d.child(div().text_size(t.text_xs).text_color(t.text_faint).child(crate::keymap::text("search"))));
                el.into_any_element()
            }
            HomePart::Clock => {
                let (now, look) = (Clock::now(), super::more::HomeLook::current(cx));
                let ms = now.now_ms + now.offset_ms;
                if self.tick.is_none() {
                    // One look a minute (or a second), and only while it is drawn: what is not on screen does not ask again.
                    let every = if look.seconds { 1_000 } else { 60_000 };
                    let wait = web_time::Duration::from_millis((every + 50 - ms.rem_euclid(every)) as u64);
                    self.tick = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(wait).await;
                        this.update(cx, |this, cx| {
                            this.tick = None;
                            cx.notify();
                        })
                        .ok();
                    }));
                }
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_end()
                            .gap(t.space_1_5)
                            .font_family(t.title_family())
                            .line_height(gpui::relative(1.2))
                            .child(div().text_size(t.text_title * 1.5).text_color(t.text_strong).child(look.time(ms).0))
                            .child(div().pb(t.space_1_5).text_size(t.text_md).text_color(t.text_muted).child(look.time(ms).1)),
                    )
                    .child(div().text_size(t.text_sm).text_color(t.text_muted).child(long_date(now.today())))
                    .when(look.zone, |d| d.child(div().text_size(t.text_xs).text_color(t.text_faint).child(super::more::zone(now.offset_ms))))
                    .into_any_element()
            }
            HomePart::Weather => {
                let part = self.weather.get_or_insert_with(|| {
                    let v = cx.new(|cx| super::weather::WeatherPart::new(crate::crash::data_dir(), cx));
                    let sub = cx.subscribe(&v, |_, _, ev: &super::weather::WeatherSet, cx| cx.emit(HomeEvent::Weather(ev.0.clone())));
                    (v, sub)
                });
                part.0.clone().into_any_element()
            }
            HomePart::Notebook => {
                let d = self.data.as_ref()?;
                let s = &self.shelf;
                let line = |icon: IconName, text: String| {
                    div().flex().items_center().gap(t.space_2).text_size(t.text_sm).text_color(t.text).child(Icon::new(icon).size(t.icon_sm).color(t.text_muted)).child(div().min_w_0().truncate().child(text))
                };
                col()
                    .gap(t.space_1_5)
                    .child(self.heading(s.name.clone(), t))
                    .child(line(IconName::FileText, folio_i18n::tr!("shell-home-notebook-pages", count = d.pages)))
                    .children((d.folders > 0).then(|| line(IconName::Folder, folio_i18n::tr!("shell-home-notebook-folders", count = d.folders))))
                    .child(line(IconName::CircleCheck, folio_i18n::tr!("shell-home-notebook-tasks", count = self.open_tasks)))
                    .children((d.done_tasks > 0).then(|| line(IconName::Check, folio_i18n::tr!("shell-home-notebook-done", count = d.done_tasks))))
                    .children((d.size > 0).then(|| line(IconName::BookOpen, crate::backups::size_label(d.size))))
                    .child(line(IconName::Lock, if s.encrypted { folio_i18n::tr!("shell-home-notebook-locked") } else { folio_i18n::tr!("shell-home-notebook-plain") }))
                    .children(s.synced.then(|| line(IconName::Cloud, folio_i18n::tr!("shell-home-notebook-cloud"))))
                    .children(s.last_backup.map(|ms| line(IconName::History, folio_i18n::tr!("shell-home-notebook-backup", when = relative_time(&self.clock, ms)))))
                    .into_any_element()
            }
            HomePart::News => {
                let version = env!("CARGO_PKG_VERSION");
                let mut c = col().gap(t.space_1_5).child(self.heading(folio_i18n::tr!("shell-home-news-title", version = version), t));
                for i in 1..=4 {
                    let text = folio_i18n::tr(&format!("shell-home-news-{i}"));
                    c = c.child(div().flex().gap(t.space_2).text_color(t.text).child(div().flex_none().mt(t.space_2).size(t.space_1).rounded(t.radius_full).bg(t.accent)).child(div().flex_1().min_w_0().child(text)));
                }
                c.child(
                    div().flex().child(
                        Button::new("home-news-all", folio_i18n::tr!("shell-home-news-all"))
                            .ghost()
                            .sm()
                            .trailing_icon(IconName::ExternalLink)
                            .on_click(cx.listener(|_, _, _, cx| crate::kinds::open_url(cx, folio_update::updater::RELEASES_PAGE_URL))),
                    ),
                )
                .into_any_element()
            }
            HomePart::Tip => {
                let n = self.clock.today().rem_euclid(TIPS) + 1;
                let key = |id: &str| crate::keymap::text(id);
                let args = [("search", key("search")), ("quill", key("quill")), ("zen", key("zen"))];
                col().child(self.heading(p.label(), t)).child(div().text_size(t.text_sm).text_color(t.text).child(tip(n, &args))).into_any_element()
            }
            other => return self.part_more(other, t, window, cx),
        })
    }

    fn leaf(&self, l: &Leaf, what: &str, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let id = l.id.clone();
        let icon = match &l.emoji {
            Some(e) => folio_ui::Glyph::new(e.clone()).size(t.icon_md).into_any_element(),
            None => Icon::new(if l.folder { IconName::Folder } else { IconName::FileText }).size(t.icon_md).color(t.text_muted).into_any_element(),
        };
        let el = folio_ui::tap(SharedString::from(format!("home-{what}-{}", l.id)))
            .min_h(t.control_lg)
            .max_w_full()
            .px(t.space_2_5)
            .flex()
            .items_center()
            .gap(t.space_2)
            .rounded(t.radius_md)
            .cursor_pointer()
            .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| this.open(&id, ev, cx)))
            .child(icon)
            .child(div().min_w_0().truncate().text_color(t.text_strong).child(title_or_untitled(&l.title)));
        tabbable(el, t).into_any_element()
    }
}

/// The tip `n`, with the shortcuts it names as they are now.
fn tip(n: i64, keys: &[(&str, String)]) -> String {
    let mut s = folio_i18n::tr(&format!("shell-home-tip-{n}"));
    for (k, v) in keys {
        s = s.replace(&format!("[{k}]"), v);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::HomePart::*;
    use super::*;

    #[test]
    fn parts_are_kept_and_strange_ones_left_out() {
        for p in [HomeParts::default(), HomeParts(vec![]), HomeParts(HomePart::ALL.to_vec())] {
            assert_eq!(HomeParts::from_json(&p.to_json()), p);
        }
        assert_eq!(HomeParts::from_json(&json!(["tip", "what", "tip", 3, "today"])).0, [Tip, Today]);
        assert_eq!(HomeParts::from_json(&Value::Null), HomeParts::default());
    }

    #[test]
    fn each_part_moves_in_its_column() {
        let mut p = HomeParts::default();
        p.up(Capture);
        assert_eq!(p.0, [Today, Next, Capture, Calendar, Writing]);
        p.up(Today);
        p.place(Today, Calendar);
        assert_eq!(p.0, [Today, Next, Capture, Calendar, Writing]);
        p.place(Today, Writing);
        assert_eq!(p.columns().0, [Next, Writing, Today]);
        p.place(Today, Next);
        assert_eq!(p.columns().0, [Today, Next]);
        p.toggle(Next);
        p.toggle(Tip);
        assert_eq!(p.columns(), (vec![Today], vec![Capture, Calendar, Tip], vec![Writing]));
    }

    #[test]
    fn what_is_alone_fills_the_big_column() {
        assert_eq!(HomeParts(vec![Writing, Clock]).columns(), (vec![Writing], vec![Clock], vec![]));
        assert_eq!(HomeParts(vec![Writing]).columns(), (vec![], vec![], vec![Writing]));
    }

    #[test]
    fn every_tip_is_written_and_names_its_shortcuts() {
        let keys = ["search", "quill", "zen"].map(|k| (k, "X".to_string()));
        for l in folio_i18n::Lang::ALL {
            for n in 1..=TIPS {
                let id = format!("shell-home-tip-{n}");
                assert_ne!(folio_i18n::tr_in(l, &id, None), id);
            }
        }
        for n in 1..=TIPS {
            assert!(!tip(n, &keys).contains('['));
        }
    }
}
