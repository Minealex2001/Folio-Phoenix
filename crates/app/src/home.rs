//! The Home screen ("Inicio"): greeting, stat cards, today's tasks, recent
//! notes, recent activity, a month calendar and quick capture. It only shows
//! data; the app (`screens.rs`) loads it and performs what the view asks for
//! through `HomeEvent`.

use folio_store::queries::days_from_civil;
use folio_store::{Activity, ActivityKind, RecentPage, TaskItem, TaskPriority};
use folio_ui::data::{MiniCalendar, QuickCapture};
use folio_ui::motion::{Edge, replay_id, slide_in, stagger};
use folio_ui::prelude::*;
use folio_ui::surfaces::{EmptyState, StatCard}; 
use folio_ui::{Tokens, tokens};
use gpui::{
    AnyElement, ClickEvent, Context, Entity, EventEmitter, IntoElement, ParentElement, Render, SharedString, Styled, Subscription,
    Window, div, prelude::*,
};

use crate::cal_home::AgendaRow;
use crate::cal_model::hm;
use crate::calendar_view::{cal_color, join_color, join_icon};
use crate::clock::{Clock, due_label, greeting, long_date, relative, compact_date, step_month};
use crate::capture::{CaptureEvent, CaptureField, NewTask};
use crate::overview::{HomeData, HomeRequest};
use crate::tasks::{plain_text, rich};

pub enum HomeEvent {
    /// Open a page (`new_tab`: in a tab of its own), optionally at a block.
    OpenPage { page_id: String, new_tab: bool, block: Option<String> },
    NewNote,
    /// The checkbox of a task was clicked.
    ToggleTask(TaskItem),
    /// A line typed in the quick-capture task field.
    AddTask(NewTask),
    /// The calendar month or day changed: the app reloads Home data.
    Refresh,
    ShowTasks,
    ShowMeetings,
    ShowCalendar,
    /// An event (or timed task) of «Próximos eventos» was clicked: open the calendar on its day with
    /// its detail card (`key` is the calendar item's key).
    OpenEvent { day: i64, key: String },
    /// A line typed in the quick-capture event field.
    AddEvent(crate::cal_composer::EventDraft),
}

pub struct HomeView {
    data: Option<HomeData>,
    open_tasks: i64,
    clock: Clock,
    year: i32,
    month: u32,
    selected_day: Option<i64>,
    /// Weekday the calendar week starts on (0 Monday, 5 Saturday, 6 Sunday).
    week_start: u32,
    adding: bool,
    quick: Option<Entity<CaptureField>>,
    _quick_sub: Option<Subscription>,
    adding_event: bool,
    quick_event: Option<Entity<CaptureField>>,
    _quick_event_sub: Option<Subscription>,
    /// Bumped whenever the screen is shown, so the card entrance plays again.
    epoch: usize,
}

impl EventEmitter<HomeEvent> for HomeView {}

fn title_or_untitled(t: &str) -> SharedString {
    if t.trim().is_empty() { "Sin título".into() } else { t.to_string().into() }
}

impl HomeView {
    pub fn new(_cx: &mut Context<Self>) -> Self {
        let clock = Clock::now();
        let (y, m, _) = folio_store::queries::civil_from_days(clock.today());
        Self {
            data: None,
            open_tasks: 0,
            clock,
            year: y as i32,
            month: m,
            selected_day: None,
            week_start: 0,
            adding: false,
            quick: None,
            _quick_sub: None,
            adding_event: false,
            quick_event: None,
            _quick_event_sub: None,
            epoch: 0,
        }
    }

    /// What the calendar currently shows (the app passes it to the loader).
    pub fn request(&self) -> HomeRequest {
        HomeRequest { year: self.year, month: self.month, selected_day: self.selected_day }
    }

    /// The week start before the first draw (no notification needed).
    pub fn start_week_on(&mut self, first: u32) {
        self.week_start = first;
    }

    /// The «La semana empieza en» setting.
    pub fn set_week_start(&mut self, first: u32, cx: &mut Context<Self>) {
        if self.week_start != first {
            self.week_start = first;
            cx.notify();
        }
    }

    pub fn show_again(&mut self, cx: &mut Context<Self>) {
        self.epoch += 1;
        let clock = Clock::now();
        // Midnight passed while the app was open: follow the new today.
        if clock.today() != self.clock.today() {
            let (y, m, _) = folio_store::queries::civil_from_days(clock.today());
            self.year = y as i32;
            self.month = m;
        }
        self.clock = clock;
        cx.notify();
    }

    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.data = None;
        self.selected_day = None;
        self.adding = false;
        self.adding_event = false;
        cx.notify();
    }

    pub fn set_data(&mut self, data: HomeData, open_tasks: i64, clock: Clock, cx: &mut Context<Self>) {
        self.data = Some(data);
        self.open_tasks = open_tasks;
        self.clock = clock;
        cx.notify();
    }

    fn open(&mut self, page_id: &str, ev: &ClickEvent, cx: &mut Context<Self>) {
        let new_tab = ev.modifiers().control || ev.modifiers().platform || ev.is_middle_click();
        cx.emit(HomeEvent::OpenPage { page_id: page_id.to_string(), new_tab, block: None });
    }

    /// Open the quick event line under the capture tiles (the task line closes).
    fn begin_add_event(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.adding_event = true;
        self.adding = false;
        if self.quick_event.is_none() {
            let field = cx.new(|cx| CaptureField::for_events("home-quick-event", "Nuevo evento… prueba «cena mañana 21:00»", window, cx));
            let sub = cx.subscribe_in(&field, window, |this, _, ev: &CaptureEvent, _, cx| match ev {
                CaptureEvent::Event(draft) => {
                    this.adding_event = false;
                    cx.emit(HomeEvent::AddEvent(draft.clone()));
                    cx.notify();
                }
                CaptureEvent::Escape => {
                    this.adding_event = false;
                    cx.notify();
                }
                CaptureEvent::Submit(_) => {}
            });
            self.quick_event = Some(field);
            self._quick_event_sub = Some(sub);
        }
        if let Some(f) = &self.quick_event {
            f.update(cx, |f, cx| {
                f.clear(window, cx);
                f.focus(window, cx);
            });
        }
        cx.notify();
    }

    fn begin_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.adding = true;
        self.adding_event = false;
        if self.quick.is_none() {
            let field = cx.new(|cx| CaptureField::new("home-quick-task", "Nueva tarea… prueba «mañana», p1, #etiqueta", window, cx));
            let sub = cx.subscribe_in(&field, window, |this, _, ev: &CaptureEvent, _, cx| match ev {
                CaptureEvent::Submit(task) => cx.emit(HomeEvent::AddTask(task.clone())),
                CaptureEvent::Escape => {
                    this.adding = false;
                    cx.notify();
                }
                CaptureEvent::Event(_) => {}
            });
            self.quick = Some(field);
            self._quick_sub = Some(sub);
        }
        if let Some(f) = &self.quick {
            f.update(cx, |f, cx| {
                f.clear(window, cx);
                f.focus(window, cx);
            });
        }
        cx.notify();
    }

    fn set_month(&mut self, delta: i32, cx: &mut Context<Self>) {
        (self.year, self.month) = step_month(self.year, self.month, delta);
        cx.emit(HomeEvent::Refresh);
        cx.notify();
    }

    fn pick_day(&mut self, dom: u32, cx: &mut Context<Self>) {
        let day = days_from_civil(self.year as i64, self.month as i64, dom as i64);
        self.selected_day = if self.selected_day == Some(day) { None } else { Some(day) };
        cx.emit(HomeEvent::Refresh);
        cx.notify();
    }

    // -- pieces ----------------------------------------------------------------------------

    fn stats(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let d = self.data.as_ref();
        let num = |v: Option<i64>| -> String { v.map(|v| v.to_string()).unwrap_or_else(|| "…".into()) };
        let card = |s: StatCard| s.flex_1().min_w(t.sidebar_width * 0.5);
        div()
            .flex()
            .flex_wrap()
            .gap(t.space_3)
            .child(card(
                StatCard::new(IconName::CircleCheck, num(d.map(|_| self.open_tasks)), "Tareas pendientes")
                    .id("stat-tasks")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(HomeEvent::ShowTasks))),
            ))
            .child(card(StatCard::new(IconName::Feather, num(d.map(|d| d.edited_today)), "Notas editadas hoy").id("stat-edited")))
            .child(card(StatCard::new(IconName::FileText, num(d.map(|d| d.pages)), "Notas en total").id("stat-pages")))
            .child(card(
                StatCard::new(IconName::Video, num(d.map(|d| d.meetings)), "Reuniones")
                    .id("stat-meetings")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(HomeEvent::ShowMeetings))),
            ))
            .into_any_element()
    }

    fn task_row(&self, item: &TaskItem, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity();
        let id = item.block_id.clone();
        let item_c = item.clone();
        let check = Checkbox::new(SharedString::from(format!("home-check-{id}")), item.done).on_change({
            let view = view.clone();
            move |_, _, cx| {
                let it = item_c.clone();
                view.update(cx, |v, cx| v.toggle_task(it, cx));
            }
        });
        let text: AnyElement = if item.done {
            div().truncate().line_through().text_color(t.text_faint).child(plain_text(&item.text)).into_any_element()
        } else {
            div().min_w_0().overflow_hidden().child(rich(&item.text).color(t.text).truncate()).into_any_element()
        };
        let overdue = !item.done && item.due.as_deref().is_some_and(|d| d < self.clock.today_iso().as_str());
        let (page, block) = (item.page_id.clone(), item.block_id.clone());
        div()
            .id(SharedString::from(format!("home-task-{id}")))
            .h(t.control_lg)
            .flex()
            .items_center()
            .gap(t.space_3)
            .px(t.space_2)
            .mx(-t.space_2)
            .rounded(t.radius_sm)
            .text_size(t.text_body)
            .cursor_pointer()
            .hover(|s| s.bg(t.surface_hover))
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(HomeEvent::OpenPage { page_id: page.clone(), new_tab: false, block: Some(block.clone()) })
            }))
            .child(check)
            .child(div().flex_1().min_w_0().child(text))
            .children(item.due.as_deref().map(|d| {
                div()
                    .flex_none()
                    .text_size(t.text_xs)
                    .text_color(if overdue { t.danger_text } else { t.text_faint })
                    .child(due_label(d, self.clock.today()))
            }))
            .children(item.priority.map(|p| {
                let c = match p {
                    TaskPriority::Highest | TaskPriority::High => t.warning,
                    TaskPriority::Medium => t.info,
                    TaskPriority::Low | TaskPriority::Lowest => t.text_faint,
                };
                div().w(t.space_4).h(t.space_1).flex_none().rounded(t.radius_full).bg(c)
            }))
            .into_any_element()
    }

    fn toggle_task(&mut self, mut item: TaskItem, cx: &mut Context<Self>) {
        // The row flips at once; the write and the reload follow through the app.
        if let Some(d) = &mut self.data
            && let Some(t) = d.today_tasks.iter_mut().find(|x| x.block_id == item.block_id)
        {
            t.done = !t.done;
            self.open_tasks += if t.done { -1 } else { 1 };
            item.done = t.done;
        }
        cx.emit(HomeEvent::ToggleTask(item));
        cx.notify();
    }

    /// «9 de diciembre»-style heading of a group of the agenda: Hoy, Mañana or «lun 14 dic».
    fn agenda_heading(&self, day: i64) -> String {
        let today = self.clock.today();
        match day - today {
            0 => "Hoy".into(),
            1 => "Mañana".into(),
            _ => {
                let wd = ["lun", "mar", "mié", "jue", "vie", "sáb", "dom"][crate::clock::weekday(day)];
                format!("{wd} {}", compact_date(day, folio_store::queries::civil_from_days(today).0))
            }
        }
    }

    fn agenda_row(&self, r: &AgendaRow, i: usize, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let (day, key) = (r.day, r.key.clone());
        let time = match (r.start_min, r.end_min) {
            (Some(s), _) => hm(s),
            (None, _) => "Todo el día".to_string(),
        };
        let epoch = self.epoch;
        let color = cal_color(t, &r.color);
        let mut row = div()
            .id(SharedString::from(format!("home-event-{i}")))
            .min_h(t.control_lg)
            .flex()
            .items_center()
            .gap(t.space_3)
            .px(t.space_2)
            .mx(-t.space_2)
            .py(t.space_1)
            .rounded(t.radius_sm)
            .cursor_pointer()
            .hover(|s| s.bg(t.surface_hover))
            .when(r.past, |d| d.opacity(0.55))
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(HomeEvent::OpenEvent { day, key: key.clone() })))
            .child(div().flex_none().w(gpui::px(66.)).whitespace_nowrap().text_size(t.text_xs).text_color(t.text_muted).child(time))
            .child(div().flex_none().w(t.space_1).h(t.space_6).rounded(t.radius_full).bg(color))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().truncate().text_size(t.text_body).text_color(t.text_strong).child(title_or_untitled(&r.title)))
                    .when(!r.place.is_empty(), |d| d.child(div().truncate().text_size(t.text_xs).text_color(t.text_faint).child(r.place.clone())))
                    .when(r.task && r.place.is_empty(), |d| d.child(div().text_size(t.text_xs).text_color(t.text_faint).child("Tarea"))),
            );
        if let Some(j) = r.join.clone().filter(|_| !r.past) {
            row = row.child(
                Button::new(SharedString::from(format!("home-join-{i}")), "Unirse")
                    .sm()
                    .brand(join_color(j.kind))
                    .icon(join_icon(j.kind))
                    .tooltip(format!("Unirse a {}", j.kind.name()))
                    .on_click(move |_, _, cx| {
                        // Only the link opens: the click must not also open the event.
                        cx.stop_propagation();
                        crate::kinds::open_url(cx, &j.url);
                    }),
            );
        }
        stagger(row, replay_id(format!("home-event-in-{i}-{}", r.key), epoch), t, i, std::time::Duration::from_millis(45), t.motion_slow).into_any_element()
    }

    fn agenda_card(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut card = Card::new()
            .icon(IconName::Calendar)
            .title("Próximos eventos")
            .action(IconButton::new("home-open-calendar", IconName::ArrowRight).tooltip("Abrir el calendario").on_click(cx.listener(
                |_, _, _, cx| cx.emit(HomeEvent::ShowCalendar),
            )))
            .flex_1()
            .min_w(t.sidebar_width + t.space_10);
        match &self.data {
            None => {}
            Some(d) if d.agenda.is_empty() => {
                card = card.child(
                    div().py(t.space_4).flex().flex_col().gap(t.space_2).child(
                        div().text_size(t.text_sm).text_color(t.text_muted).child("No tienes eventos en los próximos días."),
                    ).child(
                        Button::new("home-empty-event", "Crear un evento").ghost().sm().icon(IconName::Plus).on_click(cx.listener(
                            |this, _, window, cx| this.begin_add_event(window, cx),
                        )),
                    ),
                );
            }
            Some(d) => {
                let mut last = None;
                for (i, r) in d.agenda.iter().enumerate() {
                    if last != Some(r.day) {
                        last = Some(r.day);
                        card = card.child(
                            div().pt(if i == 0 { gpui::px(0.) } else { t.space_2 }).pb(t.space_0_5).text_size(t.text_xs).text_color(t.text_faint).child(self.agenda_heading(r.day)),
                        );
                    }
                    card = card.child(self.agenda_row(r, i, t, cx));
                }
            }
        }
        card.into_any_element()
    }

    fn tasks_card(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let dated = self.data.as_ref().is_some_and(|d| d.today_is_dated);
        let mut card = Card::new()
            .icon(IconName::CircleCheck)
            .title(if dated { "Tareas de hoy" } else { "Tareas pendientes" })
            .action(IconButton::new("home-add-task", IconName::Plus).tooltip("Añadir tarea").on_click(cx.listener(
                |this, _, window, cx| this.begin_add(window, cx),
            )))
            .flex_1()
            .min_w(t.sidebar_width + t.space_10);
        match &self.data {
            None => {}
            Some(d) if d.today_tasks.is_empty() => {
                card = card.child(div().py(t.space_4).text_size(t.text_sm).text_color(t.text_muted).child("Nada pendiente. ¡Buen trabajo!"));
            }
            Some(d) => {
                for it in &d.today_tasks {
                    card = card.child(self.task_row(it, t, cx));
                }
                card = card.child(
                    div().pt(t.space_2).child(
                        Button::new("home-all-tasks", "Ver todas las tareas")
                            .ghost()
                            .sm()
                            .trailing_icon(IconName::ArrowRight)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(HomeEvent::ShowTasks))),
                    ),
                );
            }
        }
        card.into_any_element()
    }

    fn note_row(&self, p: &RecentPage, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let (a, b) = (p.page_id.clone(), p.page_id.clone());
        div()
            .id(SharedString::from(format!("home-note-wrap-{i}")))
            .on_aux_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                if ev.is_middle_click() {
                    this.open(&b, ev, cx);
                }
            }))
            .child(
                ListRow::new(title_or_untitled(&p.title))
                    .id(SharedString::from(format!("home-note-{i}")))
                    .icon(IconName::FileText)
                    .secondary(relative(&self.clock, p.last_edit_ms))
                    .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| this.open(&a, ev, cx))),
            )
            .into_any_element()
    }

    fn notes_card(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let year = folio_store::queries::civil_from_days(self.clock.today()).0;
        let (title, filtered) = match self.selected_day {
            Some(day) => (format!("Notas del {}", compact_date(day, year)), true),
            None => ("Notas recientes".to_string(), false),
        };
        let mut card = Card::new().icon(IconName::FileText).title(title).flex_1().min_w(t.sidebar_width + t.space_10);
        if filtered {
            card = card.action(Button::new("home-clear-day", "Ver recientes").ghost().sm().on_click(cx.listener(|this, _, _, cx| {
                this.selected_day = None;
                cx.emit(HomeEvent::Refresh);
                cx.notify();
            })));
        }
        if let Some(d) = &self.data {
            let pages = if filtered { &d.day_pages } else { &d.recent };
            if pages.is_empty() {
                let msg = if filtered { "No se editó ninguna nota ese día." } else { "Aún no has editado ninguna nota." };
                card = card.child(div().py(t.space_4).text_size(t.text_sm).text_color(t.text_muted).child(msg));
            }
            for (i, p) in pages.iter().enumerate() {
                card = card.child(self.note_row(p, i, cx));
            }
        }
        card.into_any_element()
    }

    fn activity_card(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut card = Card::new().icon(IconName::Activity).title("Actividad reciente").flex_1().min_w(t.sidebar_width + t.space_10);
        if let Some(d) = &self.data {
            if d.activity.is_empty() {
                card = card.child(div().py(t.space_2).text_size(t.text_sm).text_color(t.text_muted).child("Todavía no hay actividad."));
            }
            for (i, a) in d.activity.iter().enumerate() {
                card = card.child(self.activity_row(a, i, cx));
            }
        }
        card.into_any_element()
    }

    fn activity_row(&self, a: &Activity, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let (icon, verb, what) = match a.kind {
            ActivityKind::PageEdited => (IconName::FileText, "Has editado ", title_or_untitled(&a.page_title)),
            ActivityKind::PageCreated => (IconName::Plus, "Has creado ", title_or_untitled(&a.page_title)),
            ActivityKind::PageTrashed => (IconName::Trash2, "Moviste a la papelera ", title_or_untitled(&a.page_title)),
            ActivityKind::TaskCompleted => (
                IconName::CircleCheck,
                "Completaste ",
                a.text.as_deref().map(plain_text).filter(|s| !s.trim().is_empty()).map(SharedString::from).unwrap_or_else(|| title_or_untitled(&a.page_title)),
            ),
        };
        let page = a.page_id.clone();
        let mut row = ListRow::new("")
            .id(SharedString::from(format!("home-activity-{i}")))
            .icon(icon)
            .rich_title(RichText::new().text(verb).strong(what))
            .trailing_text(relative(&self.clock, a.ts_ms));
        if a.kind != ActivityKind::PageTrashed {
            row = row.on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| this.open(&page, ev, cx)));
        }
        row.into_any_element()
    }

    fn side_column(&self, t: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity();
        let today = self.clock.today();
        let (ty, tm, td) = folio_store::queries::civil_from_days(today);
        let in_month = ty as i32 == self.year && tm == self.month;
        let selected = self.selected_day.and_then(|d| {
            let (y, m, dd) = folio_store::queries::civil_from_days(d);
            (y as i32 == self.year && m == self.month).then_some(dd)
        });
        let calendar = MiniCalendar::new("home-calendar", self.year, self.month)
            .week_start(self.week_start)
            .today(in_month.then_some(td))
            .selected(selected)
            .event_days(self.data.as_ref().map(|d| d.event_days.clone()).unwrap_or_default())
            .note_days(self.data.as_ref().map(|d| d.edit_days.clone()).unwrap_or_default())
            .on_prev(cx.listener(|this, _, _, cx| this.set_month(-1, cx)))
            .on_next(cx.listener(|this, _, _, cx| this.set_month(1, cx)))
            .on_select({
                let view = view.clone();
                move |dom, _, cx| view.update(cx, |v, cx| v.pick_day(dom, cx))
            });
        let capture = QuickCapture::new("home-capture")
            .on_note(cx.listener(|_, _, _, cx| cx.emit(HomeEvent::NewNote)))
            .on_task(cx.listener(|this, _, window, cx| this.begin_add(window, cx)))
            .on_event(cx.listener(|this, _, window, cx| this.begin_add_event(window, cx)));
        let mut cap = Card::new().icon(IconName::Zap).title("Captura rápida").child(capture);
        if self.adding
            && let Some(editor) = &self.quick
        {
            cap = cap.child(
                div()
                    .mt(t.space_3)
                    .flex()
                    .flex_col()
                    .gap(t.space_1)
                    .child(editor.clone())
                    .child(div().text_size(t.text_xs).text_color(t.text_faint).child(format!("Enter la añade a «Bandeja de entrada» · Esc cierra · {} abre Tareas", crate::wording::shortcut("Mod+Mayús+T")))),
            );
        }
        if self.adding_event
            && let Some(editor) = &self.quick_event
        {
            cap = cap.child(
                div()
                    .mt(t.space_3)
                    .flex()
                    .flex_col()
                    .gap(t.space_1)
                    .child(editor.clone())
                    .child(div().text_size(t.text_xs).text_color(t.text_faint).child("Enter lo crea en tu primer calendario (con hora, o de todo el día) · Esc cierra")),
            );
        }
        let legend = div()
            .flex()
            .items_center()
            .gap(t.space_3)
            .px(t.space_2)
            .text_size(t.text_xs)
            .text_color(t.text_faint)
            .child(div().flex().items_center().gap(t.space_1).child(div().size(t.space_1).rounded(t.radius_full).bg(t.accent)).child("Eventos"))
            .child(div().flex().items_center().gap(t.space_1).child(div().size(t.space_1).rounded(t.radius_full).bg(t.text_faint)).child("Notas editadas"));
        div()
            .flex()
            .flex_col()
            .gap(t.space_3)
            .w(t.side_panel_width)
            .flex_none()
            .child(calendar)
            .child(legend)
            .child(cap)
            .into_any_element()
    }
}

impl Render for HomeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let epoch = self.epoch;
        let enter = |el: AnyElement, name: &'static str, grow: bool| -> AnyElement {
            let wrap = if grow { div().flex_1().min_w(t.content_max_width * 0.7) } else { div().flex_none() };
            slide_in(
                wrap.child(el),
                SharedString::from(format!("home-{name}-{epoch}")),
                &t,
                Edge::Bottom,
                t.space_2,
                t.motion_slow,
            )
            .into_any_element()
        };
        let empty_notebook = self.data.as_ref().is_some_and(|d| d.pages == 0);
        let header = div()
            .flex()
            .flex_col()
            .gap(t.space_1)
            .child(div().text_size(t.text_md).text_color(t.text_muted).child(long_date(self.clock.today())))
            .child(PageHeader::new(greeting(self.clock.hour())).subtitle("Aquí tienes un resumen de tu día."));

        let mut left = div().flex().flex_col().gap(t.space_3).w_full();
        left = left.child(header).child(self.stats(&t, cx));
        if empty_notebook {
            left = left.child(
                EmptyState::new(IconName::FileText, "Tu libreta está vacía")
                    .description("Crea tu primera nota o añade una tarea con la captura rápida.")
                    .action(Button::new("home-first-note", "Crear una nota").primary().icon(IconName::Plus).on_click(
                        cx.listener(|_, _, _, cx| cx.emit(HomeEvent::NewNote)),
                    )),
            );
        } else {
            left = left
                .child(div().flex().flex_wrap().gap(t.space_3).child(self.agenda_card(&t, cx)).child(self.tasks_card(&t, cx)))
                .child(div().flex().flex_wrap().gap(t.space_3).child(self.notes_card(&t, cx)).child(self.activity_card(&t, cx)));
        }
        let left = enter(left.into_any_element(), "left", true);
        let right = enter(self.side_column(&t, cx), "right", false);

        div()
            .id("home-scroll")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .child(
                // Two columns while they fit; below that the right column wraps under the left one.
                div()
                    .w_full()
                    .max_w(t.content_max_width * 1.7)
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .gap(t.space_5)
                    .px(t.space_6)
                    .py(t.space_8)
                    .child(left)
                    .child(right),
            )
    }
}
