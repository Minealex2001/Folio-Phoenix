//! What every step of importing and exporting has in common: the landscape on top, which stays while the steps
//! change under it, with where the notes come from and where they go; and the big title (asked for by the
//! owner, 2026-12-28: «rehacer todo el panel para que tenga el mismo diseño»). The sun crosses the sky as the
//! work advances.

use folio_ui::hero::{Landscape, Look};
use folio_ui::motion::{Edge, glided, pop_in, replay_id, slide_in};
use folio_ui::prelude::*;
use folio_ui::{Tokens, tap};
use gpui::prelude::*;
use gpui::{Animation, AnimationExt as _, AnyElement, Context, Pixels, SharedString, Window, div, px};

use super::from::Source;
use super::{ImpexView, Job, Phase};

/// Hours of the sky at the first step and at the end.
const DAWN: f32 = 7.5;
const EVENING: f32 = 17.;

/// How far along a step is: what decides which way the next one comes in.
pub(super) fn rank(p: Phase) -> usize {
    match p {
        Phase::Choose => 0,
        Phase::NotionWays | Phase::OldList | Phase::Teamspaces | Phase::IsNotebook => 1,
        Phase::Steps | Phase::Connect | Phase::OldUnlock => 2,
        Phase::Pick => 3,
        Phase::Running | Phase::Copying => 4,
        Phase::Done => 5,
    }
}

/// The big title of a step and the line under it.
pub(super) fn title(t: &Tokens, title: String, sub: String) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(t.space_1)
        .pb(t.space_2)
        .child(div().font_family(t.title_family()).text_size(px(26.)).line_height(gpui::relative(1.2)).text_color(t.text_strong).child(title))
        .children((!sub.is_empty()).then(|| div().text_color(t.text_muted).child(sub)))
        .into_any_element()
}

/// A big number and what it counts.
pub(super) fn number(t: &Tokens, n: AnyElement, word: String) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .child(div().font_family(t.title_family()).text_size(px(30.)).line_height(gpui::relative(1.15)).text_color(t.text_strong).child(n))
        .child(div().text_color(t.text_muted).child(word))
}

pub(super) fn numbers(t: &Tokens, all: impl IntoIterator<Item = gpui::Div>) -> AnyElement {
    div().flex().flex_wrap().gap_x(t.space_6).gap_y(t.space_2).py(t.space_2).children(all).into_any_element()
}

impl ImpexView {
    /// Which step the arrow on the landscape goes to.
    fn before(&self) -> Option<Phase> {
        match self.phase {
            Phase::NotionWays | Phase::OldList | Phase::Teamspaces | Phase::IsNotebook => Some(Phase::Choose),
            Phase::Steps => Some(self.before_steps()),
            Phase::Connect => Some(Phase::NotionWays),
            Phase::OldUnlock => (self.old_run.is_none()).then_some(Phase::OldList),
            Phase::Pick => Some(Phase::Connect),
            Phase::Choose | Phase::Running | Phase::Copying | Phase::Done => None,
        }
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        let Some(to) = self.before() else { return };
        match self.phase {
            Phase::Connect => {
                self.far_stop(cx);
                self.far_leave(true, cx);
            }
            Phase::Teamspaces => self.teamspaces.clear(),
            Phase::IsNotebook => self.ts_sources.clear(),
            Phase::OldUnlock => return self.back_to_list(cx),
            _ => {}
        }
        self.go(to, cx);
    }

    /// The hour of the sky.
    fn hour(&self) -> f32 {
        let part = match self.phase {
            Phase::Running | Phase::Copying => 0.35 + 0.6 * self.advance(),
            Phase::Done if self.summary.as_ref().is_some_and(|s| s.bad) => 0.6,
            Phase::Done => 1.,
            p => 0.1 * rank(p) as f32,
        };
        DAWN + (EVENING - DAWN) * part
    }

    /// Its height, and the landscape with everything on it.
    pub(super) fn banner(&self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> (Pixels, AnyElement) {
        let home = crate::home_header::HomeHeaderPrefs::current(cx);
        let bad = self.phase == Phase::Done && self.summary.as_ref().is_some_and(|s| s.bad);
        let e = self.presence.epoch();
        let radius = if t.phone.is_some() { px(22.) } else { t.radius_lg };
        let height = px(glided("impex-banner-h", t, if self.phase == Phase::Done { 170. } else { 128. }, t.motion_slow, 0., window, cx));
        let hour = glided("impex-hour", t, self.hour(), t.motion_slower * 2, 0., window, cx);
        let grey = glided("impex-grey", t, if bad { 0.6 } else { 0. }, t.motion_slow, 0., window, cx);
        let land = Landscape::window(replay_id("impex-land", e), Look { scene: home.scene, tint: home.tint, hour }).sky_lane(280., 500.).radius(radius).animated();
        let row = div().absolute().top(t.space_5).left(t.space_5).flex().items_center().gap(t.space_2_5).children(self.before().map(|_| {
            tap("impex-back")
                .flex_none()
                .size(px(34.))
                .rounded_full()
                .bg(t.surface)
                .shadow_sm()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .tooltip(Tooltip::text(folio_i18n::tr!("common-back")))
                .on_click(cx.listener(|this, _, _, cx| this.back(cx)))
                .child(Icon::new(IconName::ArrowLeft).size(t.icon_md).color(t.text))
        }));
        let el = div()
            .relative()
            .size_full()
            // (taller, so that only its upper corners are round)
            .child(div().absolute().top_0().left_0().w_full().h(height + radius).child(land))
            .children((grey > 0.).then(|| div().absolute().top_0().left_0().size_full().rounded_t(radius).bg(t.surface.opacity(grey))))
            .child(row.child(self.trip(t, e)));
        (height, el.into_any_element())
    }

    /// From where to where.
    fn trip(&self, t: &Tokens, epoch: usize) -> AnyElement {
        let tile = |inner: AnyElement| div().flex_none().size(px(46.)).rounded(px(13.)).bg(t.surface).shadow_md().flex().items_center().justify_center().child(inner);
        let icon = |i: IconName| Icon::new(i).size(px(24.)).color(t.accent_text).into_any_element();
        let logo = |s: Source| gpui::img(SharedString::from(format!("services/{}.png", s.logo()))).size(px(27.)).object_fit(gpui::ObjectFit::Contain).into_any_element();
        let export = matches!(self.job, Job::Export { .. });
        let old = matches!(self.phase, Phase::OldList | Phase::OldUnlock) || (!self.old.is_empty() && self.source == Source::Files && rank(self.phase) >= 4);
        let (name, theirs) = if export {
            let i = super::exporters().get(self.format).map(|(x, _)| super::exporter_icon(&x.id)).unwrap_or(IconName::Upload);
            (format!("to-{}", self.format), tile(icon(i)).into_any_element())
        } else if matches!(self.job, Job::SectionOut { .. }) {
            ("section".into(), tile(icon(IconName::Layers)).into_any_element())
        } else if old {
            ("old".into(), tile(icon(IconName::History)).into_any_element())
        } else if self.phase == Phase::Choose && matches!(self.job, Job::ImportNew { .. }) {
            // One over another: all of them, or those that fit on a phone.
            let fit = if t.phone.is_some() { 5 } else { Source::APPS.len() };
            let all = Source::APPS.into_iter().take(fit).enumerate().map(|(i, s)| tile(logo(s)).when(i > 0, |d| d.ml(px(-8.))));
            ("all".into(), div().flex().children(all).into_any_element())
        } else if self.source == Source::Files {
            ("files".into(), tile(icon(IconName::FileText)).into_any_element())
        } else {
            (self.source.logo().to_string(), tile(logo(self.source)).into_any_element())
        };
        let ours = tile(icon(IconName::Leaf));
        let busy = matches!(self.phase, Phase::Running | Phase::Copying);
        let dot = |a: f32| div().size(px(3.)).rounded_full().bg(t.text_muted.opacity(a));
        let line = div().flex().gap(px(4.));
        let line = if busy && !t.reduce_motion {
            // Something goes along it.
            let color = t.text_muted;
            line.with_animation("impex-dots", Animation::new(std::time::Duration::from_millis(1200)).repeat(), move |d, v| {
                d.children((0..6).map(|i| {
                    let far = (v * 8. - 1. - i as f32).abs();
                    div().size(px(3.)).rounded_full().bg(color.opacity(0.3 + 0.7 * (1. - far / 2.).max(0.)))
                }))
            })
            .into_any_element()
        } else {
            line.children((0..6).map(|_| dot(0.6))).into_any_element()
        };
        let row = div().flex().items_center().gap(t.space_2_5);
        if export {
            let to = pop_in(div().child(theirs), SharedString::from(format!("impex-to-{name}-{epoch}")), t);
            row.child(slide_in(ours, replay_id("impex-from", epoch), t, Edge::Left, px(16.), t.motion_slow)).child(line).child(to).into_any_element()
        } else {
            let from = slide_in(div().child(theirs), SharedString::from(format!("impex-from-{name}-{epoch}")), t, Edge::Left, px(16.), t.motion_slow);
            row.child(from).child(line).child(pop_in(ours, replay_id("impex-to", epoch), t)).into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_comes_after_the_one_it_goes_back_to() {
        for (p, before) in [(Phase::Pick, Phase::Connect), (Phase::Connect, Phase::NotionWays), (Phase::OldUnlock, Phase::OldList), (Phase::Steps, Phase::NotionWays), (Phase::NotionWays, Phase::Choose), (Phase::Done, Phase::Copying)] {
            assert!(rank(p) > rank(before));
        }
    }
}
