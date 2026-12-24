//! «Hazlo tuyo»: colour, shape, landscape and the small things. All of it is seen at once, here and in the scene.

use folio_ui::forms::Segmented;
use folio_ui::hero::{self, Landscape};
use folio_ui::{TitleFont, Tokens};
use gpui::PathPromptOptions;

use super::*;
use crate::first_run::{system_theme_note, test_pick};
use crate::home_image;
use crate::prefs::{Accent, AppearancePref, FormatBar, NAV_LAYOUTS, WEEK_STARTS};

const THEMES: [AppearancePref; 3] = [AppearancePref::System, AppearancePref::Dark, AppearancePref::Light];

impl Onboarding {
    pub(super) fn look_pane(&mut self, tab: usize, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        match tab {
            0 => self.look_colour(t, cx),
            1 => self.look_shape(t, cx),
            2 => self.look_landscape(t, cx),
            _ => self.look_details(t, cx),
        }
    }

    fn art_h(&self) -> f32 {
        if self.short { 41. } else { 62. }
    }

    fn look_colour(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let s = &self.settings;
        let theme = Segmented::new(
            "onb-theme",
            vec![(folio_i18n::tr_static!("onb-theme-system").into(), Some(IconName::Monitor)), (folio_i18n::tr_static!("onb-theme-dark").into(), Some(IconName::Moon)), (folio_i18n::tr_static!("onb-theme-light").into(), Some(IconName::Sun))],
            THEMES.iter().position(|a| *a == s.appearance).unwrap_or(0),
        )
        .width(self.inner_w())
        .on_select(parts::select(cx, |this, i, cx| {
            this.change(|s| s.appearance = THEMES[i], cx);
            this.say([folio_i18n::tr_static!("onb-theme-say-system"), folio_i18n::tr_static!("onb-theme-say-dark"), folio_i18n::tr_static!("onb-theme-say-light")][i], None, cx);
        }));
        let accents = Accent::ALL.map(|a| {
            let on = s.accent == a;
            parts::control(t, SharedString::from(format!("onb-accent-{}", a.label())))
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .gap(t.space_1)
                .rounded(t.radius_md)
                .text_size(t.text_xs)
                .text_color(if on { t.text_strong } else { t.text_muted })
                .hover(|st| st.text_color(t.text_strong))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(43.))
                        .rounded(t.radius_full)
                        .border_2()
                        .border_color(if on { a.color(t) } else { gpui::transparent_black() })
                        .child(div().size(px(32.)).rounded(t.radius_full).bg(a.color(t))),
                )
                .child(a.label())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change(|s| s.accent = a, cx);
                    this.say(lines::accent(a), None, cx);
                }))
                .into_any_element()
        });
        let font = |id: &'static str, font: TitleFont, name: &'static str| {
            let family = if font == TitleFont::Serif { t.serif.clone() } else { t.sans.clone() };
            let art = div().font_family(family).text_size(px(26.)).text_color(t.text_strong).child("Aa");
            parts::pic(t, id, name, s.title_font == font, art, self.art_h(), cx.listener(move |this, _, _, cx| {
                this.change(|s| s.title_font = font, cx);
                this.say(if font == TitleFont::Serif { folio_i18n::tr_static!("onb-font-say-serif") } else { folio_i18n::tr_static!("onb-font-say-sans") }, None, cx);
            }))
            .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .gap(t.space_4)
            .child(parts::field(t, folio_i18n::tr_static!("onb-look-theme"), theme).child(div().text_size(t.text_2xs).text_color(t.text_faint).child(system_theme_note())))
            .child(parts::field(t, folio_i18n::tr_static!("onb-look-accent"), div().flex().gap(t.space_2).children(accents)))
            .child(parts::field(t, folio_i18n::tr_static!("onb-look-titles"), parts::pairs(t, vec![font("onb-serif", TitleFont::Serif, folio_i18n::tr_static!("onb-font-serif")), font("onb-sans", TitleFont::Sans, folio_i18n::tr_static!("onb-font-sans"))])))
            .into_any_element()
    }

    fn look_shape(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let bar = |w: f32, h: f32, c: gpui::Hsla| div().w(px(w)).h(px(h)).rounded(t.radius_xs).bg(c);
        // A window of Folio in four strokes.
        let window = |inside: gpui::Div| div().relative().w(px(86.)).h(px(if self.short { 32. } else { 48. })).rounded(t.radius_sm).border_1().border_color(t.border_strong).bg(t.bg_content).overflow_hidden().child(inside);
        let navs = NAV_LAYOUTS.iter().enumerate().map(|(i, (layout, key, _))| {
            let nav = *layout;
            let marks: Vec<_> = (0..3).map(|n| bar(if i == 0 { 5. } else { 18. }, if i == 0 { 5. } else { 3. }, if n == 0 { t.accent } else { t.text_faint })).collect();
            let side = div().flex().when(i != 0, |d| d.flex_col()).gap(px(3.)).p(px(5.)).w(px(28.)).h_full().bg(t.surface_hover).children(marks);
            parts::pic(t, SharedString::from(format!("onb-nav-{key}")), crate::prefs::nav_layout_label(*layout), self.settings.nav == nav, window(side), self.art_h(), cx.listener(move |this, _, _, cx| {
                this.change(|s| s.nav = nav, cx);
                this.say(if i == 0 { folio_i18n::tr_static!("onb-nav-say-icons") } else { folio_i18n::tr_static!("onb-nav-say-list") }, None, cx);
            }))
            .into_any_element()
        });
        let navs = navs.collect();
        let rail = crate::quill::prefs::get(cx).corner.in_rail;
        let spot = |id: &'static str, label: &'static str, in_rail: bool| {
            let dot = div().absolute().bottom(px(4.)).right(px(if in_rail { 1.5 } else { 12. })).size(px(7.)).rounded(t.radius_full).bg(t.accent);
            let page = div().size_full().child(div().p(px(6.)).flex().flex_col().gap(px(3.)).child(bar(34., 4., t.text_muted)).child(bar(50., 2., t.text_faint)).child(bar(44., 2., t.text_faint))).child(div().absolute().top_0().right_0().h_full().w(px(10.)).bg(t.surface_hover)).child(dot);
            parts::pic(t, id, label, rail == in_rail, window(page), self.art_h(), cx.listener(move |this, _, _, cx| {
                this.hub.update(cx, |h, cx| h.change_prefs(|p| p.corner.in_rail = in_rail, cx));
                this.say(if in_rail { folio_i18n::tr_static!("onb-corner-say-rail") } else { folio_i18n::tr_static!("onb-corner-say-float") }, None, cx);
                cx.notify();
            }))
            .into_any_element()
        };
        let spots = vec![spot("onb-q-float", folio_i18n::tr_static!("onb-corner-float"), false), spot("onb-q-rail", folio_i18n::tr_static!("onb-corner-rail"), true)];
        div().flex().flex_col().gap(t.space_4).child(parts::field(t, folio_i18n::tr_static!("onb-look-nav"), parts::pairs(t, navs))).child(parts::field(t, folio_i18n::tr_static!("onb-look-quill"), parts::pairs(t, spots))).into_any_element()
    }

    fn look_landscape(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let home = &self.settings.home;
        let scenes = hero::Scene::ALL.map(|scene| {
            let look = hero::Look { scene, tint: home.tint, hour: 13. };
            // The picture of one's own covers the landscape: choosing a landscape takes it off.
            let on = home.scene == scene && home.image.is_none();
            let art = Landscape::thumb(SharedString::from(format!("onb-thumb-{}", scene.key())), look).radius(px(0.));
            parts::pic(t, SharedString::from(format!("onb-scene-{}", scene.key())), scene.label(), on, div().absolute().top_0().left_0().size_full().child(art), self.art_h(), cx.listener(move |this, _, _, cx| {
                this.change(
                    |s| {
                        s.home.scene = scene;
                        s.home.image = None;
                    },
                    cx,
                );
                this.say(lines::scene(scene), Some(Gesture::Happy), cx);
            }))
            .into_any_element()
        });
        let tints = hero::Tint::ALL.map(|tint| {
            parts::Choice::new(t, tint.label())
                .selected(home.tint == tint)
                .on_click(
                    SharedString::from(format!("onb-tint-{}", tint.key())),
                    cx.listener(move |this, _, _, cx| {
                        this.change(|s| s.home.tint = tint, cx);
                        this.say(lines::tint(tint), None, cx);
                    }),
                )
                .into_any_element()
        });
        div().flex().flex_col().gap(t.space_4).child(parts::field(t, folio_i18n::tr_static!("onb-look-home"), parts::pairs(t, scenes.into()))).child(parts::field(t, folio_i18n::tr_static!("onb-look-colors"), parts::chips(t, tints))).into_any_element()
    }

    fn look_details(&mut self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let s = &self.settings;
        let bars = Segmented::new("onb-fbar", FormatBar::ALL.iter().map(|b| (b.label().into(), None)).collect(), FormatBar::ALL.iter().position(|b| *b == s.format_bar).unwrap_or(0)).width(self.inner_w()).on_select(parts::select(cx, |this, i, cx| {
            let b = FormatBar::ALL[i];
            this.change(|s| s.format_bar = b, cx);
            this.say(lines::format_bar(b), None, cx);
        }));
        let week = Segmented::new("onb-week", WEEK_STARTS.iter().map(|(d, _)| (crate::prefs::week_start_label(*d).into(), None)).collect(), WEEK_STARTS.iter().position(|(d, _)| *d == s.week_start).unwrap_or(0)).width(self.inner_w()).on_select(parts::select(cx, |this, i: usize, cx| {
            let first = WEEK_STARTS[i].0;
            this.change(|s| s.week_start = first, cx);
            this.say(lines::week(first as u32), None, cx);
        }));
        let switches = [
            parts::switch_row(t, "onb-motion", folio_i18n::tr_static!("onb-motion-title"), if self.phone.is_some() { folio_i18n::tr_static!("onb-motion-text-phone") } else { folio_i18n::tr_static!("onb-motion-text") }, s.home.motion, parts::select(cx, |this, v, cx| {
                this.change(|s| s.home.motion = v, cx);
                this.say(lines::switch("motion", v), None, cx);
            }))
            .into_any_element(),
            parts::switch_row(t, "onb-calm", folio_i18n::tr_static!("onb-calm-title"), folio_i18n::tr_static!("onb-calm-text"), s.reduce_motion, parts::select(cx, |this, v, cx| {
                this.change(|s| s.reduce_motion = v, cx);
                this.say(lines::switch("calm", v), None, cx);
            }))
            .into_any_element(),
        ];
        let picture = if s.home.image.is_some() {
            parts::path_row(t, "onb-photo-off", IconName::Image, folio_i18n::tr_static!("onb-photo-on"), folio_i18n::tr_static!("common-remove"), cx.listener(|this, _, _, cx| {
                this.change(|s| s.home.image = None, cx);
                this.say(folio_i18n::tr_static!("onb-photo-say-off"), None, cx);
            }))
        } else {
            parts::path_row(t, "onb-photo", IconName::Image, folio_i18n::tr_static!("onb-photo-use"), folio_i18n::tr_static!("onb-photo-pick"), cx.listener(|this, _, _, cx| this.pick_picture(cx)))
        };
        div()
            .flex()
            .flex_col()
            .gap(t.space_3)
            // (a phone has its bar over the keyboard)
            .children(self.phone.is_none().then(|| parts::field(t, folio_i18n::tr_static!("onb-look-fbar"), div().flex().child(bars))))
            .child(parts::field(t, folio_i18n::tr_static!("onb-look-week"), div().flex().child(week)))
            .child(parts::rows(t, switches))
            .child(picture)
            .into_any_element()
    }

    fn pick_picture(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        let forced = test_pick("FOLIO_TEST_PICK_HOME_IMAGE");
        let ask = forced.is_none().then(|| crate::picker::paths(cx, PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some(folio_i18n::tr_static!("onb-photo-prompt").into()) }));
        let Some(data) = meeting_prefs::dir(cx) else { return };
        self.task = Some(cx.spawn(async move |this, cx| {
            let picked = match (forced, ask) {
                (Some(p), _) => Some(p),
                (None, Some(rx)) => rx.await.ok().and_then(|r| r.ok()).flatten().and_then(|v| v.into_iter().next()),
                _ => None,
            };
            let Some(from) = picked else { return };
            let res = cx.background_spawn(async move { home_image::copy_in(&data, &from) }).await;
            this.update(cx, |this, cx| {
                match res {
                    Ok(name) if this.step == Step::Look => {
                        this.change(
                            |s| {
                                s.home.image = Some(name);
                                s.home.framing = crate::home_header::HomeHeaderPrefs::default().framing;
                            },
                            cx,
                        );
                        this.say(folio_i18n::tr_static!("onb-photo-say-on"), Some(Gesture::Happy), cx);
                    }
                    // The step was left meanwhile: the copy goes with the others nobody uses.
                    Ok(_) => this.tidy_pictures(cx),
                    Err(e) => {
                        crate::diag::warn("home: could not take a header picture", &[("error", crate::diag::err(&e))]);
                        this.error = Some(folio_i18n::tr_static!("onb-look-no-picture").into());
                    }
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// The copies of pictures tried and not kept.
    pub(super) fn tidy_pictures(&self, cx: &mut Context<Self>) {
        let Some(data) = meeting_prefs::dir(cx) else { return };
        let keep = self.settings.home.image.clone();
        cx.background_spawn(async move { home_image::clean(&data, keep.as_deref()) }).detach();
    }
}
