//! Parts of Home that do not come shown and look at something else than the pages: what is done the most, Quill,
//! what sounds, Folio Cloud, what repeats, bookmarks, databases and what happened last.

use folio_i18n::tr;
use folio_ui::prelude::*;
use gpui::{AnyElement, App, Context, IntoElement, ParentElement, SharedString, Styled, Window, div, prelude::*};

use super::parts::HomePart;
use super::{HomeEvent, HomeView, title_or_untitled};
use crate::clock::relative as relative_time;
use crate::home_hero::tabbable;

/// What a part asks of the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HomeGo {
    Graph,
    Templates,
    Folder,
    Import,
    Sync,
    Lock,
    Settings,
    Cloud,
    Conflict(i64),
    /// `None`: just open it.
    Quill(Option<String>),
    Music,
    MusicSettings,
    Links,
}

pub use folio_interop::home::{Columns, HomeLook, Listed, Lists, MOST, Wanted, load, zone};

/// That of this person.
pub fn look(cx: &App) -> HomeLook {
    cx.try_global::<crate::prefs::PrefsGlobal>().map(|g| g.0.home_look).unwrap_or_default()
}

/// How the open notebook is in Folio Cloud.
#[derive(Clone, Debug, Default)]
pub struct CloudShelf {
    /// `None`: nobody is signed in.
    pub email: Option<String>,
    /// How the open notebook goes; `None`: it is only on this computer.
    pub state: Option<(IconName, String)>,
    pub space: Option<String>,
    pub conflicts: Vec<(i64, String)>,
}

impl HomeView {
    fn go(what: HomeGo, cx: &mut Context<Self>) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |_, _, _, cx| cx.emit(HomeEvent::Go(what.clone())))
    }

    /// A line with its icon that goes somewhere.
    fn entry(&self, id: SharedString, icon: IconName, title: SharedString, sub: String, t: &Tokens) -> folio_ui::Tap {
        let el = folio_ui::tap(id)
            .min_h(t.control_lg)
            .w_full()
            .px(t.space_2_5)
            .py(t.space_1)
            .flex()
            .items_center()
            .gap(t.space_2)
            .rounded(t.radius_md)
            .cursor_pointer()
            .child(Icon::new(icon).size(t.icon_md).color(t.text_muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().text_color(t.text_strong).child(title))
                    .when(!sub.is_empty(), |d| d.child(div().truncate().text_size(t.text_xs).text_color(t.text_muted).child(sub))),
            );
        tabbable(el, t)
    }

    fn entries(&self, p: HomePart, empty: String, rows: Vec<AnyElement>, t: &Tokens) -> AnyElement {
        let c = div().flex().flex_col().gap(t.space_1).child(self.heading(p.label(), t));
        if rows.is_empty() {
            c.child(div().text_size(t.text_sm).text_color(t.text_muted).child(empty)).into_any_element()
        } else {
            c.child(div().flex().flex_col().mx(-t.space_2_5).children(rows)).into_any_element()
        }
    }

    fn listed(&self, what: &str, icon: IconName, l: &Listed, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let id = SharedString::from(format!("home-{what}-{}", l.block_id));
        let title = if l.title.trim().is_empty() { title_or_untitled(&l.page_title) } else { l.title.clone().into() };
        let (page_id, block) = (l.page_id.clone(), l.block_id.clone());
        let url = l.url.clone();
        self.entry(id, icon, title, l.sub.clone(), t)
            .on_click(cx.listener(move |_, ev: &gpui::ClickEvent, _, cx| match &url {
                Some(u) => crate::kinds::open_url(cx, u),
                None => cx.emit(HomeEvent::OpenPage { page_id: page_id.clone(), new_tab: ev.modifiers().secondary(cx) || ev.is_middle_click(), block: Some(block.clone()) }),
            }))
            .into_any_element()
    }

    pub(super) fn part_more(&mut self, p: HomePart, t: &Tokens, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let col = || div().flex().flex_col().gap(t.space_2);
        let chip = |id: &'static str, label: String, icon: IconName, go: HomeGo, cx: &mut Context<Self>| Button::new(id, label).outline().icon(icon).on_click(Self::go(go, cx));
        let reader = crate::peers::reader(cx);
        Some(match p {
            HomePart::Shortcuts => {
                let mut row = div().flex().flex_wrap().gap(t.space_1_5).child(chip("home-go-graph", tr!("shell-home-go-graph"), IconName::Share2, HomeGo::Graph, cx));
                if !reader {
                    row = row
                        .child(chip("home-go-templates", tr!("shell-home-go-templates"), IconName::LayoutGrid, HomeGo::Templates, cx))
                        .child(chip("home-go-folder", tr!("shell-home-go-folder"), IconName::Folder, HomeGo::Folder, cx))
                        .child(chip("home-go-import", tr!("shell-home-go-import"), IconName::Upload, HomeGo::Import, cx));
                }
                if self.shelf.synced {
                    row = row.child(chip("home-go-sync", tr!("shell-home-go-sync"), IconName::RefreshCw, HomeGo::Sync, cx));
                }
                if self.shelf.encrypted {
                    row = row.child(chip("home-go-lock", tr!("shell-home-go-lock"), IconName::Lock, HomeGo::Lock, cx));
                }
                row = row.child(chip("home-go-settings", tr!("shell-home-go-settings"), IconName::Settings, HomeGo::Settings, cx));
                col().child(self.heading(p.label(), t)).child(row).into_any_element()
            }
            HomePart::Quill if !self.shelf.quill => return None,
            HomePart::Quill => {
                let ask = |id: &'static str, label: String, cx: &mut Context<Self>| {
                    let q = label.clone();
                    self.entry(id.into(), IconName::Quill, label.into(), String::new(), t).on_click(Self::go(HomeGo::Quill(Some(q)), cx)).into_any_element()
                };
                let mut rows = vec![ask("home-quill-tasks", tr!("shell-home-quill-tasks"), cx), ask("home-quill-week", tr!("shell-home-quill-week"), cx), ask("home-quill-notes", tr!("shell-home-quill-notes"), cx)];
                rows.push(self.entry("home-quill-open".into(), IconName::MessageSquare, tr!("shell-home-quill-open").into(), String::new(), t).on_click(Self::go(HomeGo::Quill(None), cx)).into_any_element());
                self.entries(p, String::new(), rows, t)
            }
            HomePart::Music => {
                if self._music.is_none() {
                    self._music = crate::music::watch(cx);
                }
                match crate::music::home_card(t, window.scale_factor(), cx) {
                    Some(card) => col().child(self.heading(p.label(), t)).child(card).into_any_element(),
                    None => {
                        let on = crate::music::connected(cx)?;
                        let (id, label, go) = if on { ("home-music-open", tr!("shell-home-music-open"), HomeGo::Music) } else { ("home-music-set", tr!("shell-home-music-connect"), HomeGo::MusicSettings) };
                        col().child(self.heading(p.label(), t)).child(div().flex().child(chip(id, label, IconName::Music, go, cx))).into_any_element()
                    }
                }
            }
            HomePart::Cloud => {
                let c = self.shelf.cloud.clone();
                let muted = |s: String| div().text_size(t.text_sm).text_color(t.text_muted).child(s);
                let head = col().gap(t.space_1_5).child(self.heading(p.label(), t));
                let Some(email) = c.email else {
                    return Some(head.child(muted(tr!("shell-home-cloud-why"))).child(div().flex().child(chip("home-cloud-in", tr!("shell-home-cloud-in"), IconName::Cloud, HomeGo::Cloud, cx))).into_any_element());
                };
                let (icon, state) = c.state.unwrap_or((IconName::Laptop, tr!("shell-home-cloud-here")));
                let line = |icon: IconName, text: String| {
                    div().flex().items_center().gap(t.space_2).text_size(t.text_sm).text_color(t.text).child(Icon::new(icon).size(t.icon_sm).color(t.text_muted)).child(div().min_w_0().truncate().child(text))
                };
                let conflicts: Vec<_> = c
                    .conflicts
                    .iter()
                    .take(3)
                    .map(|(id, name)| {
                        self.entry(SharedString::from(format!("home-conflict-{id}")), IconName::TriangleAlert, name.clone().into(), tr!("shell-home-cloud-conflict"), t)
                            .on_click(Self::go(HomeGo::Conflict(*id), cx))
                            .into_any_element()
                    })
                    .collect();
                head.child(line(IconName::User, email))
                    .child(line(icon, state))
                    .children(c.space.map(|s| line(IconName::Server, s)))
                    .children((!conflicts.is_empty()).then(|| div().flex().flex_col().mx(-t.space_2_5).children(conflicts)))
                    .child(div().flex().child(chip("home-cloud-open", tr!("shell-home-cloud-open"), IconName::Settings, HomeGo::Cloud, cx)))
                    .into_any_element()
            }
            HomePart::Repeats => {
                let l = self.data.as_ref()?.lists.repeats.clone();
                let rows = l.iter().map(|x| self.listed("repeat", IconName::Repeat, x, t, cx)).collect();
                self.entries(p, tr!("shell-home-repeats-none"), rows, t)
            }
            HomePart::Bookmarks => {
                let l = self.data.as_ref()?.lists.bookmarks.clone();
                let rows = l.iter().map(|x| self.listed("bookmark", IconName::Link, x, t, cx)).collect();
                self.entries(p, tr!("shell-home-bookmarks-none"), rows, t)
            }
            HomePart::Databases => {
                let l = self.data.as_ref()?.lists.databases.clone();
                let rows = l.iter().map(|x| self.listed("database", IconName::Table, x, t, cx)).collect();
                self.entries(p, tr!("shell-home-databases-none"), rows, t)
            }
            HomePart::Activity => {
                use folio_store::ActivityKind as K;
                let l = self.data.as_ref()?.activity.clone();
                let rows = l
                    .iter()
                    .take(MOST)
                    .enumerate()
                    .map(|(i, a)| {
                        let (icon, what) = match a.kind {
                            K::PageEdited => (IconName::Pencil, tr!("shell-home-did-edit")),
                            K::PageCreated => (IconName::Plus, tr!("shell-home-did-create")),
                            K::PageTrashed => (IconName::Trash2, tr!("shell-home-did-trash")),
                            K::TaskCompleted => (IconName::CircleCheck, tr!("shell-home-did-task")),
                        };
                        let title = match &a.text {
                            Some(s) if !s.trim().is_empty() => SharedString::from(crate::tasks::plain_text(s)),
                            _ => title_or_untitled(&a.page_title),
                        };
                        let (id, gone) = (a.page_id.clone(), a.kind == K::PageTrashed);
                        self.entry(SharedString::from(format!("home-act-{i}")), icon, title, format!("{what} · {}", relative_time(&self.clock, a.ts_ms)), t)
                            .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                                if !gone {
                                    this.open(&id, ev, cx)
                                }
                            }))
                            .into_any_element()
                    })
                    .collect();
                self.entries(p, tr!("shell-home-activity-none"), rows, t)
            }
            // the accounts of Jira, GitHub… in this notebook (all of them kept here: nothing is asked)
            HomePart::Links => {
                let rows = crate::links::conns()
                    .into_iter()
                    .take(MOST)
                    .map(|c| {
                        let sub = if c.name.trim().is_empty() { c.user.clone() } else { c.name.clone() };
                        self.entry(SharedString::from(format!("home-link-{}", c.id)), IconName::Link, c.service.name().into(), sub, t).on_click(Self::go(HomeGo::Links, cx)).into_any_element()
                    })
                    .collect::<Vec<_>>();
                if rows.is_empty() {
                    col().child(self.heading(p.label(), t)).child(div().flex().child(chip("home-link-add", tr!("shell-home-links-connect"), IconName::Link, HomeGo::Links, cx))).into_any_element()
                } else {
                    self.entries(p, String::new(), rows, t)
                }
            }
            _ => return None,
        })
    }

    /// The options of the arranger: columns and, when it is shown, the clock.
    pub(super) fn look_options(&self, clock: bool, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx);
        let me = cx.entity();
        let set = move |me: &gpui::Entity<Self>, look: HomeLook, cx: &mut App| {
            me.update(cx, |_, cx| {
                cx.emit(HomeEvent::Look(look));
                cx.notify();
            })
        };
        let words = |s: String| div().text_size(t.text_meta).text_color(t.text_muted).child(s);
        let columns = folio_ui::forms::Segmented::new(
            "home-columns",
            vec![(folio_i18n::tr_static!("shell-home-columns-auto").into(), None), (folio_i18n::tr_static!("shell-home-columns-one").into(), None), (folio_i18n::tr_static!("shell-home-columns-two").into(), None)],
            match look.columns {
                Columns::Auto => 0,
                Columns::One => 1,
                Columns::Two => 2,
            },
        )
        .on_select({
            let me = me.clone();
            move |i, _, cx| set(&me, HomeLook { columns: [Columns::Auto, Columns::One, Columns::Two][i.min(2)], ..look }, cx)
        });
        let switch = |id: &'static str, on: bool, label: String, f: fn(&mut HomeLook, bool)| {
            let me = me.clone();
            Switch::new(id, on).label(label).on_change(move |v, _, cx| {
                let mut l = look;
                f(&mut l, v);
                set(&me, l, cx)
            })
        };
        div()
            .flex()
            .flex_col()
            .gap(t.space_4)
            .when(t.phone.is_none(), |d| d.child(div().flex().flex_col().items_start().gap(t.space_2).child(words(tr!("shell-home-columns"))).child(columns)))
            .when(clock, |d| {
                d.child(
                    div().flex().flex_col().gap(t.space_2).child(words(HomePart::Clock.label().into())).child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(t.space_5)
                            .child(switch("home-clock-12", look.twelve, tr!("shell-home-clock-twelve"), |l, v| l.twelve = v))
                            .child(switch("home-clock-s", look.seconds, tr!("shell-home-clock-seconds"), |l, v| l.seconds = v))
                            .child(switch("home-clock-z", look.zone, tr!("shell-home-clock-zone"), |l, v| l.zone = v)),
                    ),
                )
            })
            .into_any_element()
    }
}
