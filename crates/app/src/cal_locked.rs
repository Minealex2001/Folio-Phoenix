//! The «libre/ocupado» calendar over the unlock screen: what a locked encrypted notebook shows of its
//! calendar. A banner explains it («Libreta bloqueada…») with «Desbloquear», which takes the person
//! back to the password; below it the calendar screen draws the busy slots of the in-memory snapshot
//! (`cal_snapshot.rs`) with no titles. Nothing here reads the notebook.

use std::sync::Arc;

use folio_ui::motion::{Edge, fade_in, slide_in};
use folio_ui::prelude::*;
use folio_ui::primitives::Button;
use folio_ui::tokens;
use gpui::prelude::*;
use gpui::{Context, Entity, EventEmitter, FontWeight, Render, Window, div, px};

use crate::cal_snapshot::BusySnapshot;
use crate::calendar_view::CalendarScreen;

/// What the locked calendar asks of the app.
pub enum LockedCalEvent {
    /// «Desbloquear»: back to the unlock screen.
    Unlock,
}

pub struct LockedCalendar {
    screen: Entity<CalendarScreen>,
    snapshot: Arc<BusySnapshot>,
}

impl EventEmitter<LockedCalEvent> for LockedCalendar {}

impl LockedCalendar {
    pub fn new(snapshot: Arc<BusySnapshot>, week_start: u32, cx: &mut Context<Self>) -> Self {
        let screen = cx.new(|cx| CalendarScreen::locked(snapshot.clone(), cx));
        screen.update(cx, |c, cx| c.set_week_start(week_start, cx));
        Self { screen, snapshot }
    }

    /// Wipe what it holds (the app drops it when it unlocks).
    pub fn wipe(&mut self, cx: &mut Context<Self>) {
        self.screen.update(cx, |c, cx| c.wipe_locked(cx));
    }
}

impl Render for LockedCalendar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let covered = {
            let (a, b) = (self.snapshot.from, self.snapshot.to - 1);
            let year = folio_core::calendar::date::civil_from_days(crate::clock::Clock::now().today()).0;
            format!("Solo hay datos del {} al {}.", crate::clock::short_date(a, year), crate::clock::short_date(b, year))
        };
        let banner = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space_3)
            .px(t.space_4)
            .py(t.space_2_5)
            .bg(t.accent_soft)
            .border_b_1()
            .border_color(t.border_subtle)
            .child(Icon::new(IconName::Lock).size(t.icon_md).color(t.accent_text))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(t.text_sm)
                    .text_color(t.text_secondary)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_x(t.space_1)
                            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.text_strong).child("Libreta bloqueada."))
                            .child("Se ven solo los huecos ocupados, sin títulos. Los avisos del sistema tampoco muestran el contenido."),
                    )
                    .child(div().text_size(t.text_xs).text_color(t.text_faint).child(covered)),
            )
            .child(
                Button::new("locked-cal-unlock", "Desbloquear")
                    .sm()
                    .icon(IconName::Lock)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(LockedCalEvent::Unlock))),
            );
        let banner = slide_in(banner, "locked-cal-banner", &t, Edge::Top, px(8.), t.motion_slow);
        let content = div().size_full().flex().flex_col().child(banner).child(div().flex_1().min_h_0().child(self.screen.clone()));
        let content = fade_in(content, "locked-cal", &t);
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .flex_col()
            .bg(t.bg_window)
            .font_family(t.sans.clone())
            .text_size(t.text_md)
            .text_color(t.text)
            .child(content)
    }
}
