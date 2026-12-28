//! How it ended: what came in big numbers, and folded what changed on the way and what stayed out (mockup
//! `crates/ui/mockup/importar/`, «Terminado», asked for by the owner, 2026-12-28).

use folio_interop::Tally;
use folio_ui::motion::{anim, fade_in, glided_bool, replay_id};
use folio_ui::prelude::*;
use folio_ui::{Tokens, tap};
use gpui::prelude::*;
use gpui::{AnimationExt as _, AnyElement, Context, SharedString, Window, div, px};

use super::frame::{number, numbers};
use super::{ImpexView, Source};

/// One kind of thing that changed or stayed out.
pub(super) struct Item {
    pub(super) text: String,
    /// How many (0: the text says it).
    pub(super) n: usize,
    pub(super) examples: Vec<String>,
}

#[derive(Default)]
pub(super) struct Ended {
    pub(super) title: String,
    pub(super) sub: String,
    pub(super) bad: bool,
    /// There is a copy to go on with (`notion.rs`).
    pub(super) halted: bool,
    pub(super) nums: Vec<(usize, String)>,
    pub(super) changed: Vec<Item>,
    pub(super) out: Vec<Item>,
    pub(super) notes: Vec<String>,
    /// Which of the two lists are open.
    pub(super) open: [bool; 2],
}

pub(super) fn items(t: &Tally) -> Vec<Item> {
    t.0.iter().map(|(text, n, ex)| Item { text: text.clone(), n: *n, examples: ex.clone() }).collect()
}

impl Ended {
    pub(super) fn good(title: String, sub: String) -> Self {
        Self { title, sub, ..Self::default() }
    }

    pub(super) fn bad(title: String, sub: String) -> Self {
        Self { title, sub, bad: true, ..Self::default() }
    }

    /// Pages, databases and files; what there is none of is not said (but for the pages).
    pub(super) fn counted(mut self, pages: usize, databases: usize, files: usize) -> Self {
        let words = [
            (pages, folio_i18n::tr!("data-impex-word-pages", count = pages as i64)),
            (databases, folio_i18n::tr!("data-impex-word-databases", count = databases as i64)),
            (files, folio_i18n::tr!("data-impex-word-files", count = files as i64)),
        ];
        self.nums = words.into_iter().enumerate().filter(|(i, w)| *i == 0 || w.0 > 0).map(|(_, w)| w).collect();
        self
    }

    pub(super) fn noted(mut self, note: String) -> Self {
        self.notes.push(note);
        self
    }

    pub(super) fn tallied(mut self, changed: &Tally, out: &Tally) -> Self {
        self.changed = items(changed);
        self.out = items(out);
        self
    }

    /// What an import brought and how.
    pub(super) fn import(r: &folio_interop::ImportReport, source: Source, sub: String) -> Self {
        let title = if source.name().is_empty() { folio_i18n::tr!("data-impex-here") } else { folio_i18n::tr!("data-impex-here-of", app = source.name()) };
        let mut e = Self::good(title, sub).counted(r.pages as usize, r.databases as usize, r.attachments as usize).tallied(&r.approximations, &r.skipped);
        e.notes.extend(r.vault_notes.iter().cloned());
        if r.canvases > 0 {
            e.notes.push(folio_i18n::tr!("data-impex-n-canvases", count = r.canvases as i64));
        }
        if r.sections > 0 {
            e.notes.push(folio_i18n::tr!("data-impex-n-sections", count = r.sections as i64));
        }
        e
    }
}

/// A dot in a soft ring.
fn dot(t: &Tokens, color: gpui::Hsla) -> gpui::Div {
    div().flex_none().size(px(12.)).rounded_full().bg(color.opacity(0.25)).flex().items_center().justify_center().child(div().size(px(6.)).rounded_full().bg(color)).mr(t.space_1)
}

impl ImpexView {
    pub(super) fn ended(&self, t: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(s) = &self.summary else { return Vec::new() };
        let e = self.presence.epoch();
        let mut all = Vec::new();
        if !s.nums.is_empty() {
            let nums = s.nums.iter().enumerate().map(|(i, (n, word))| {
                let n = *n;
                // They count up.
                let count = if t.reduce_motion {
                    div().child(n.to_string()).into_any_element()
                } else {
                    div().with_animation(replay_id(SharedString::from(format!("impex-n{i}")), e), anim(t, t.motion_slower * 2, t.ease_out), move |d, v| d.child(((n as f32 * v).round() as usize).to_string())).into_any_element()
                };
                number(t, count, word.clone())
            });
            all.push(numbers(t, nums));
        }
        let line = || div().border_t_1().border_color(t.border_subtle);
        let kinds = s.changed.len();
        let outs: usize = s.out.iter().map(|i| i.n.max(1)).sum();
        for (k, (list, color, text)) in [
            (&s.changed, t.warning, folio_i18n::tr!("data-impex-changed", count = kinds as i64)),
            (&s.out, t.danger, folio_i18n::tr!("data-impex-left-out", count = outs as i64)),
        ]
        .into_iter()
        .enumerate()
        {
            if list.is_empty() {
                continue;
            }
            let open = s.open[k];
            let turn = glided_bool(SharedString::from(format!("impex-turn-{k}")), t, open, t.motion_base, 0., window, cx);
            let head = tap(SharedString::from(format!("impex-fold-{k}")))
                .flex()
                .items_center()
                .gap(t.space_2)
                .py(t.space_2_5)
                .rounded(t.radius_sm)
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(s) = &mut this.summary {
                        s.open[k] = !s.open[k];
                    }
                    cx.notify();
                }))
                .child(dot(t, color))
                .child(div().flex_1().min_w_0().text_color(t.text).child(text))
                .child(gpui::svg().path(IconName::ChevronRight.path()).size(t.icon_sm).text_color(t.text_faint).with_transformation(gpui::Transformation::rotate(gpui::percentage(turn * 0.25))));
            let body = open.then(|| {
                let rows = list.iter().map(|i| {
                    let more = i.n.saturating_sub(i.examples.len()).max(0);
                    let chip = |s: String| {
                        div()
                            .max_w(px(260.))
                            .truncate()
                            .px(t.space_2)
                            .rounded(t.radius_sm)
                            .bg(t.surface_sunken)
                            .border_1()
                            .border_color(t.border_subtle)
                            .text_size(t.text_sm)
                            .text_color(t.text_muted)
                            .child(s)
                    };
                    let mut chips: Vec<_> = i.examples.iter().map(|x| chip(x.clone())).collect();
                    if more > 0 {
                        chips.push(chip(if i.examples.is_empty() { more.to_string() } else { format!("+{more}") }));
                    }
                    div()
                        .flex()
                        .flex_col()
                        .gap(t.space_1)
                        .child(div().text_color(t.text_secondary).child(i.text.clone()))
                        .children((!chips.is_empty()).then(|| div().flex().flex_wrap().gap(t.space_1).children(chips)))
                });
                fade_in(div().flex().flex_col().gap(t.space_2_5).pl(px(24.)).pb(t.space_3).children(rows), SharedString::from(format!("impex-open-{k}")), t)
            });
            all.push(line().child(head).children(body).into_any_element());
        }
        let mut last: Option<AnyElement> = self.far_revoke();
        for (i, n) in s.notes.iter().enumerate() {
            let end = (i + 1 == s.notes.len()).then(|| last.take()).flatten();
            all.push(line().flex().items_center().gap(t.space_2).py(t.space_2_5).child(dot(t, t.accent)).child(div().flex_1().min_w_0().text_color(t.text).child(n.clone())).children(end).into_any_element());
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_there_is_gets_a_number() {
        let nums = |e: Ended| e.nums.into_iter().map(|n| n.0).collect::<Vec<_>>();
        assert_eq!(nums(Ended::default().counted(3, 0, 2)), [3, 2]);
        assert_eq!(nums(Ended::default().counted(0, 0, 0)), [0]);
        let mut t = Tally::default();
        t.add("x", Some("a"));
        t.add("x", None);
        let i = items(&t);
        assert_eq!((i[0].n, i[0].examples.len()), (2, 1));
    }
}
