//! «Qué usa cada cosa» (Ajustes › Quill › Modelo y proveedor; owner, 2026-12-15: «reuniones usa la IA en local, el
//! chat usa bring your own key… incluso más desgranado: resumen, nombres, preguntas, que en cada uno puedas elegir un
//! modelo si quieres y si no, un botón de aplicar todo a todos»). One row per [`Task`] with a
//! picker of the same look as the chat's model chip (`connections.rs`): «Igual que el chat», every connection with its
//! models and where each one sends, and «No usar». Memory never follows the chat to the cloud: choosing a model there
//! asks first, because from then on it sends on its own. The data is
//! `prefs.rs` (`QuillPrefs::tasks`, `task_target`); every job asks `ProviderSetup::for_task`.

use folio_i18n::tr;
use folio_llm::ProviderKind;
use folio_ui::forms::{SettingsGroup, SettingsRow, SettingsSection};
use folio_ui::motion::{fade_in, replay_id};
use folio_ui::overlays::{Popover, floating_presence};
use folio_ui::prelude::*;
use gpui::prelude::*;
use gpui::{AnyElement, ClickEvent, Context, FontWeight, SharedString, div, point, px};

use super::connections::{chip_groups, engine_models, kind_icon, short_model};
use super::prefs::{Active, Connection, QuillPrefs, Task, TaskChoice, effective_kind_of, is_local_connection};
use super::service::{QuillEvent, QuillHub};

/// «modelo · conexión» of a target.
fn target_label(c: &Connection, model: &str) -> String {
    let m = super::service::model_display(c.kind, model);
    let m = if m.trim().is_empty() { tr!("quillset-tasks-test-model") } else { short_model(&m) };
    let name = match (c.kind, super::backend::fake_as()) {
        (ProviderKind::Fake, Some(k)) => tr!("quillset-conn-test-name", name = k.label()),
        _ => c.display_name(),
    };
    format!("{m} · {name}")
}

/// The choice as it really applies (a removed connection or a model no longer offered show as what they fall back to).
pub fn shown_choice(p: &QuillPrefs, t: Task, engine: &[String]) -> TaskChoice {
    if t == Task::Chat {
        return p.active.clone().map(TaskChoice::Use).unwrap_or(TaskChoice::Off);
    }
    let target = p.task_target_with(t, engine);
    match p.task_choice_with(t, engine) {
        TaskChoice::Off => TaskChoice::Off,
        _ if target.is_none() => {
            if t.chosen_apart() || !p.configured() {
                TaskChoice::Off
            } else {
                TaskChoice::SameAsChat
            }
        }
        TaskChoice::SameAsChat if t.chosen_apart() => target.map(|(c, m)| TaskChoice::Use(Active { connection: c.id, model: m })).unwrap_or(TaskChoice::Off),
        TaskChoice::SameAsChat => TaskChoice::SameAsChat,
        TaskChoice::Use(a) => match target {
            Some((c, m)) if c.id == a.connection && m == a.model => TaskChoice::Use(a),
            _ => TaskChoice::SameAsChat,
        },
    }
}

/// The words of «No usar» for a task.
fn off_label(t: Task) -> String {
    if t == Task::Memory { tr!("quillset-tasks-dont-learn") } else { tr!("quillset-tasks-dont-use") }
}

impl QuillHub {
    /// The section «Qué usa cada cosa».
    pub(crate) fn settings_tasks(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let p = self.prefs.clone();
        let engine = engine_models();
        let mut group = SettingsGroup::new();
        for task in Task::ALL.into_iter() {
            let mut row = SettingsRow::new(task.label()).description(task.description()).control(self.task_trigger(task, &p, &engine, t, cx));
            if let Some(below) = self.task_below(task, &p, &engine, t, cx) {
                row = row.below(below);
            }
            group = group.row(row);
        }
        let all_chat = Task::ALL.iter().filter(|x| !matches!(x, Task::Chat | Task::Memory)).all(|x| p.task_choice_with(*x, &engine) == TaskChoice::SameAsChat);
        let chat_local = p.task_target_with(Task::Chat, &engine).is_some_and(|(c, _)| is_local_connection(&c));
        let memory_same = p.task_choice_with(Task::Memory, &engine) == TaskChoice::SameAsChat;
        let done = all_chat && (memory_same || !chat_local);
        let apply = Button::new("quill-task-all", tr!("quillset-tasks-use-chat-all"))
            .sm()
            .outline()
            .icon(IconName::Layers)
            .disabled(done || !p.configured())
            .on_click(cx.listener(|this, _, _, cx| this.tasks_follow_chat(cx)));
        let menu = self.render_task_menu(t, cx);
        SettingsSection::new(tr!("quillset-tasks-section"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(t.space_3)
                    .w_full()
                    .child(div().text_size(t.text_sm).text_color(t.text_muted).child(tr!("quillset-tasks-section-desc")))
                    .child(group)
                    .child(div().flex().child(apply))
                    .children(menu),
            )
            .into_any_element()
    }

    /// The button that opens a task's picker: what it uses now and where that goes.
    fn task_trigger(&mut self, task: Task, p: &QuillPrefs, engine: &[String], t: &folio_ui::Tokens, cx: &mut Context<Self>) -> AnyElement {
        let choice = shown_choice(p, task, engine);
        let target = p.task_target_with(task, engine);
        let (label, icon) = match (&choice, &target) {
            (TaskChoice::Off, _) if task == Task::Chat => (tr!("quillset-tasks-no-model"), IconName::Sparkles),
            (TaskChoice::Off, _) => (off_label(task), IconName::CircleX),
            (TaskChoice::SameAsChat, _) => (tr!("quillset-tasks-same-as-chat"), IconName::MessageSquare),
            (TaskChoice::Use(a), Some((c, _))) => (target_label(c, &a.model), kind_icon(effective_kind_of(c))),
            (TaskChoice::Use(a), None) => (a.model.clone(), IconName::Sparkles),
        };
        let place = target.as_ref().filter(|_| choice != TaskChoice::Off).map(|(c, _)| is_local_connection(c));
        let open = self.conns.task_menu.is_open() && self.conns.task_menu_for == task;
        let epoch = self.conns.task_epoch;
        folio_ui::tap(SharedString::from(format!("quill-task-pick-{}", task.id())))
            .flex()
            .flex_none()
            .items_center()
            .gap(t.space_1_5)
            .w(px(300.))
            .h(px(30.))
            .px(t.space_2)
            .rounded(t.radius_md)
            .border_1()
            .border_color(if open { t.accent_border } else { t.border })
            .bg(if open { t.surface_hover } else { t.bg_content })
            .cursor_pointer()
            .hover(|s| s.bg(t.surface_hover))
            .text_size(t.text_sm)
            .text_color(if choice == TaskChoice::Off { t.text_muted } else { t.text })
            .child(Icon::new(icon).size(t.icon_xs).color(t.text_faint))
            .child(fade_in(div().flex_1().min_w_0().truncate().child(label), replay_id(format!("quill-task-l-{}", task.id()), epoch), t))
            .children(place.map(|local| {
                div()
                    .flex_none()
                    .text_size(t.text_2xs)
                    .text_color(if local { t.text_faint } else { t.warning })
                    .child(if local { tr!("quillset-tasks-local") } else { tr!("quillset-tasks-leaves") })
            }))
            .child(Icon::new(if open { IconName::ChevronUp } else { IconName::ChevronDown }).size(t.icon_xs).color(t.text_faint))
            .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| this.toggle_task_menu(ev, task, cx)))
            .into_any_element()
    }

    /// What is said under a row: where meetings go, Memory's rule, what «Igual que el chat» is now.
    fn task_below(&mut self, task: Task, p: &QuillPrefs, engine: &[String], t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let epoch = self.conns.task_epoch;
        let small = |s: String| div().text_size(t.text_xs).text_color(t.text_faint).child(s);
        let target = p.task_target_with(task, engine);
        let choice = shown_choice(p, task, engine);
        let el: AnyElement = if task == Task::Memory {
            let far = target.as_ref().map(|(c, _)| effective_kind_of(c)).filter(|k| !super::learn::is_local(*k));
            let mut col = div().flex().flex_col().gap(t.space_1_5).child(match far {
                Some(k) => div().flex().items_center().gap(t.space_1).child(Icon::new(IconName::Cloud).size(t.icon_xs).color(t.warning)).child(small(if p.memory.sources(k).next().is_some() { tr!("quillset-tasks-memory-sent", name = k.label()) } else { tr!("quillset-memset-not-allowed", name = k.label()) })),
                None if cfg!(target_arch = "wasm32") => small(tr!("quillui-memory-learns-needs-far")),
                None => small(tr!("quillset-tasks-memory-local")),
            });
            if far.is_none() && cfg!(not(target_arch = "wasm32")) && p.local_models(engine).is_empty() {
                col = col.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(t.space_2)
                        .child(div().flex().items_center().gap(t.space_1).text_size(t.text_xs).text_color(t.warning).child(Icon::new(IconName::TriangleAlert).size(t.icon_xs).color(t.warning)).child(tr!("quillset-tasks-needs-local")))
                        .child(Button::new("quill-task-mem-add", tr!("quillset-tasks-add-local")).sm().ghost().icon(IconName::Plus).on_click(cx.listener(|this, _, _, cx| this.open_add_connection(cx)))),
                );
            }
            col.into_any_element()
        } else if task.is_meeting() && choice != TaskChoice::Off && target.as_ref().is_some_and(|(c, _)| !is_local_connection(c)) {
            let k = target.as_ref().map(|(c, _)| effective_kind_of(c)).unwrap_or(ProviderKind::Fake);
            div()
                .flex()
                .items_center()
                .gap(t.space_1)
                .child(Icon::new(IconName::Cloud).size(t.icon_xs).color(t.warning))
                .child(small(tr!("quillset-tasks-meetings-sent", name = k.label())))
                .into_any_element()
        } else if choice == TaskChoice::Off && task != Task::Chat {
            small(tr!("quillset-tasks-off-note")).into_any_element()
        } else if choice == TaskChoice::SameAsChat
            && let Some((c, m)) = &target
        {
            small(tr!("quillset-tasks-now", target = target_label(c, m))).into_any_element()
        } else {
            return None;
        };
        Some(fade_in(div().child(el), replay_id(format!("quill-task-b-{}", task.id()), epoch), t).into_any_element())
    }

    fn toggle_task_menu(&mut self, ev: &ClickEvent, task: Task, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        if self.conns.task_menu.is_open() && self.conns.task_menu_for == task {
            self.conns.task_menu.set(false, hold, cx);
            return;
        }
        let pos = ev.position();
        self.conns.task_menu_pos = point(pos.x - px(160.), pos.y + px(18.));
        self.conns.task_menu_for = task;
        self.conns.task_menu.set(true, hold, cx);
        self.refresh_servers(cx);
    }

    fn close_task_menu(&mut self, cx: &mut Context<Self>) {
        let hold = tokens(cx).motion_base;
        self.conns.task_menu.set(false, hold, cx);
    }

    /// Choose `choice` for `task` (Chat: the model of the next questions, as the chip does).
    pub(crate) fn choose_task(&mut self, task: Task, choice: TaskChoice, cx: &mut Context<Self>) {
        self.close_task_menu(cx);
        if task == Task::Chat {
            if let TaskChoice::Use(a) = choice {
                self.use_model(&a.connection, &a.model, cx);
            }
            self.conns.task_epoch += 1;
            cx.notify();
            return;
        }
        if task.chosen_apart()
            && let TaskChoice::Use(a) = &choice
            && let Some(c) = self.prefs.connection(&a.connection).filter(|c| !is_local_connection(c))
        {
            let kind = effective_kind_of(&c);
            let m = &self.prefs.memory;
            let kinds: Vec<_> = super::learn::SOURCES.into_iter().filter(|k| m.wanted(*k)).collect();
            // (with every source off nothing is sent: turning one on asks)
            if !kinds.is_empty() && (!self.prefs.has_consent(kind) || kinds.iter().any(|k| m.needs_warning(*k, Some(kind)))) {
                self.ask_consent_to(kind, Some(c.base_url()), super::service::AfterConsent::Learn { model: Some(a.clone()), kinds }, cx);
                return;
            }
        }
        self.put_task(task, choice, cx);
    }

    /// The user let `kind` learn from `kinds` in this notebook, with `model` if they were choosing it.
    pub(crate) fn learn_agreed(&mut self, kind: ProviderKind, model: Option<Active>, kinds: Vec<folio_quill::memory::MemorySourceKind>, cx: &mut Context<Self>) {
        self.change_prefs(|p| kinds.into_iter().for_each(|k| p.memory.set(k, true, Some(kind))), cx);
        if let Some(a) = model {
            self.put_task(Task::Memory, TaskChoice::Use(a), cx);
        }
    }

    fn put_task(&mut self, task: Task, choice: TaskChoice, cx: &mut Context<Self>) {
        let mut ok = false;
        let c2 = choice.clone();
        self.change_prefs(|p| ok = p.set_task(task, c2), cx);
        if !ok {
            cx.emit(QuillEvent::Toast { message: tr!("quillset-tasks-gone"), error: true });
            return;
        }
        self.conns.task_epoch += 1;
        crate::diag::info("quill: model per task", &[("task", task.id().into()), ("choice", match &choice {
            TaskChoice::SameAsChat => "chat",
            TaskChoice::Off => "off",
            TaskChoice::Use(_) => "model",
        }
        .into())]);
        cx.notify();
    }

    /// «Usar el modelo del chat en todo»: every task follows the chat; Memory only when the chat's model is on this
    /// computer.
    pub(crate) fn tasks_follow_chat(&mut self, cx: &mut Context<Self>) {
        let chat_local = self.prefs.task_target(Task::Chat).is_some_and(|(c, _)| is_local_connection(&c));
        self.change_prefs(
            |p| {
                for t in Task::ALL.into_iter().filter(|t| *t != Task::Chat && (*t != Task::Memory || chat_local)) {
                    p.set_task(t, TaskChoice::SameAsChat);
                }
            },
            cx,
        );
        self.conns.task_epoch += 1;
        let message = if chat_local {
            tr!("quillset-tasks-all-chat")
        } else {
            let mem = self.prefs.task_target(Task::Memory).map(|(c, m)| target_label(&c, &m));
            match mem {
                Some(m) => tr!("quillset-tasks-all-chat-except-memory", model = m.as_str()),
                None => tr!("quillset-tasks-all-chat-no-memory"),
            }
        };
        cx.emit(QuillEvent::Toast { message, error: false });
        cx.notify();
    }

    /// The picker of the task whose button was pressed.
    fn render_task_menu(&mut self, t: &folio_ui::Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.conns.task_menu.mounted() {
            return None;
        }
        let task = self.conns.task_menu_for;
        let p = self.prefs.clone();
        let engine = engine_models();
        let chosen = shown_choice(&p, task, &engine);
        let epoch = self.conns.task_epoch;
        let groups = chip_groups(&p, &engine, &self.conns.servers);
        let row = |id: String, on: bool| {
            folio_ui::tap(SharedString::from(id))
                .flex()
                .flex_none()
                .items_center()
                .gap(t.space_2)
                .min_h(t.tree_row)
                .rounded(t.radius_sm)
                .cursor_pointer()
                .text_size(t.text_sm)
                .text_color(if on { t.text_strong } else { t.text })
                .when(on, |d| d.bg(t.accent_soft))
                .when(!on, |d| d.hover(|s| s.bg(t.surface_raised_hover)))
        };
        let check = |on: bool, id: String| on.then(|| fade_in(div().flex_none().child(Icon::new(IconName::Check).size(t.icon_sm).color(t.accent)), replay_id(id, epoch), t));
        let mut list = div().id("quill-task-list").flex().flex_col().max_h(px(360.)).overflow_y_scroll();
        if task != Task::Chat && !task.chosen_apart() {
            let on = chosen == TaskChoice::SameAsChat;
            let now = p.task_target_with(Task::Chat, &engine).map(|(c, m)| target_label(&c, &m)).unwrap_or_else(|| tr!("quillset-tasks-no-model-lower"));
            list = list.child(
                row("quill-task-same".into(), on)
                    .px(t.space_2)
                    .child(Icon::new(IconName::MessageSquare).size(t.icon_sm).color(t.text_secondary))
                    .child(div().flex_1().min_w_0().truncate().child(tr!("quillset-tasks-same-as-chat-now", now = now.as_str())))
                    .children(check(on, "quill-task-same-c".into()))
                    .on_click(cx.listener(move |this, _, _, cx| this.choose_task(task, TaskChoice::SameAsChat, cx))),
            );
        }
        if groups.is_empty() {
            list = list.child(div().px(t.space_2).py(t.space_2).text_size(t.text_sm).text_color(t.text_muted).child(tr!("quillset-conn-none")));
        }
        for (gi, g) in groups.into_iter().enumerate() {
            let local = p.connection(&g.connection).is_some_and(|c| is_local_connection(&c));
            let shown_kind = p.connection(&g.connection).map(|c| effective_kind_of(&c)).unwrap_or(g.kind);
            list = list.child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(t.space_2)
                    .px(t.space_2)
                    .pt(t.space_2)
                    .pb(t.space_1)
                    .child(Icon::new(kind_icon(shown_kind)).size(t.icon_xs).color(t.text_faint))
                    .child(div().flex_1().min_w_0().truncate().text_size(t.text_xs).font_weight(FontWeight::SEMIBOLD).text_color(t.text_muted).child(g.title.clone()))
                    .child(div().flex_none().text_size(t.text_2xs).text_color(if local { t.text_faint } else { t.warning }).child(if local { tr!("quillset-tasks-local") } else { tr!("quillset-tasks-leaves") })),
            );
            for (mi, m) in g.models.iter().enumerate() {
                let on = matches!(&chosen, TaskChoice::Use(a) if a.connection == g.connection && &a.model == m);
                let choice = TaskChoice::Use(Active { connection: g.connection.clone(), model: m.clone() });
                list = list.child(
                    row(format!("quill-task-m-{gi}-{mi}"), on)
                        .pl(t.space_5)
                        .pr(t.space_2)
                        .child(div().flex_1().min_w_0().truncate().child(super::service::model_display(g.kind, m)))
                        .children(check(on, format!("quill-task-mc-{gi}-{mi}")))
                        .on_click(cx.listener(move |this, _, _, cx| this.choose_task(task, choice.clone(), cx))),
                );
            }
        }
        if task != Task::Chat {
            let on = chosen == TaskChoice::Off;
            list = list.child(div().h_px().mx(t.space_1).my(t.space_1).bg(t.border_subtle)).child(
                row("quill-task-off".into(), on)
                    .px(t.space_2)
                    .child(Icon::new(IconName::CircleX).size(t.icon_sm).color(t.text_secondary))
                    .child(div().flex_1().min_w_0().truncate().child(off_label(task)))
                    .children(check(on, "quill-task-off-c".into()))
                    .on_click(cx.listener(move |this, _, _, cx| this.choose_task(task, TaskChoice::Off, cx))),
            );
        }
        let mut card = Popover::new().width(px(340.)).padding(t.space_1).child(list);
        if task.chosen_apart() {
            card = card.child(div().px(t.space_2).pt(t.space_1).pb(t.space_1).text_size(t.text_xs).text_color(t.text_faint).child(tr!("quillset-tasks-memory-menu")));
        }
        if p.local_models(&engine).is_empty() && task.chosen_apart() {
            card = card.child(
                folio_ui::tap("quill-task-menu-add")
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(t.space_2)
                    .h(t.tree_row)
                    .px(t.space_2)
                    .rounded(t.radius_sm)
                    .cursor_pointer()
                    .text_size(t.text_sm)
                    .hover(|s| s.bg(t.surface_raised_hover))
                    .child(Icon::new(IconName::Plus).size(t.icon_md).color(t.text_secondary))
                    .child(tr!("quillset-tasks-add-local-menu"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_task_menu(cx);
                        this.open_add_connection(cx);
                    })),
            );
        }
        // (a press inside never takes the focus away from what had it)
        let card = div().capture_any_mouse_down(|_, w, _| w.prevent_default()).child(card);
        let me = cx.entity();
        floating_presence(self.conns.task_menu_pos, card, &self.conns.task_menu, move |_, cx| me.update(cx, |this, cx| this.close_task_menu(cx)), cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn(id: &str, kind: ProviderKind, models: &[&str]) -> Connection {
        Connection { id: id.into(), kind, name: String::new(), region: None, url: String::new(), models: models.iter().map(|m| m.to_string()).collect(), legacy_key: false }
    }

    #[test]
    fn the_shown_choice_follows_what_really_applies() {
        let mut p = QuillPrefs { enabled: true, ..Default::default() };
        p.connections.push(conn("m", ProviderKind::Mistral, &["mistral-small-latest"]));
        p.connections.push(conn("o", ProviderKind::Ollama, &["qwen3:8b"]));
        assert!(p.set_active("m", "mistral-small-latest"));
        assert_eq!(shown_choice(&p, Task::Editor, &[]), TaskChoice::SameAsChat);
        // Memory: the chat is in the cloud, so the first local model
        assert_eq!(shown_choice(&p, Task::Memory, &[]), TaskChoice::Use(Active { connection: "o".into(), model: "qwen3:8b".into() }));
        // a choice of a removed connection shows as what it falls back to
        p.tasks.insert(Task::MeetingSummary, TaskChoice::Use(Active { connection: "gone".into(), model: "x".into() }));
        assert_eq!(shown_choice(&p, Task::MeetingSummary, &[]), TaskChoice::SameAsChat);
        assert_eq!(target_label(&p.connection("o").unwrap(), "qwen3:8b"), "qwen3:8b · Ollama");
    }
}
