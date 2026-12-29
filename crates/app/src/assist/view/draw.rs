//! What is seen of it. The measures are those of the mockup, times «Tamaño».

use super::*;

/// What the hour of a line of the answer is followed by.
fn hour_of(p: &Para) -> Option<(&str, &str)> {
    if !matches!(p.kind, ParaKind::Bullet | ParaKind::Text) {
        return None;
    }
    let n = p.text.find(|c: char| !(c.is_ascii_digit() || c == ':' || c == '.'))?;
    let (at, rest) = p.text.split_at(n);
    let (h, m) = at.split_once([':', '.'])?;
    let ok = (1..=2).contains(&h.len()) && m.len() == 2 && h.parse::<u8>().is_ok_and(|h| h < 24) && m.parse::<u8>().is_ok_and(|m| m < 60);
    let rest = rest.trim_start().trim_start_matches(['—', '–', '-', ':', '·', ',']).trim();
    (ok && !rest.is_empty() && p.kind == ParaKind::Bullet).then_some((at, rest))
}

impl Pill {
    fn mode(&self, cx: &App) -> Mode {
        match &self.brain.seen {
            Seen::Listening => Mode::Listen,
            Seen::Thinking => Mode::Think,
            Seen::Answer if self.mouth.on() => Mode::Speak,
            Seen::Answer if self.working(cx) => Mode::Think,
            _ => Mode::Rest,
        }
    }

    /// Nothing of the answer is there yet.
    fn working(&self, cx: &App) -> bool {
        !self.consent && self.turn_of(cx).is_some_and(|t| t.text.is_empty() && matches!(t.state, TurnState::Working(_) | TurnState::Streaming) && live(t).is_none())
    }

    fn unfinished(&self, cx: &App) -> bool {
        self.turn_of(cx).is_some_and(|t| matches!(t.state, TurnState::Working(_) | TurnState::Streaming))
    }

    /// What Quill does while this is seen, and the small sign beside him.
    fn acting(&self, cx: &App) -> (Pose, Option<Prop>, Option<IconName>) {
        match &self.brain.seen {
            Seen::Idle => (Pose::Idle, None, None),
            Seen::Listening => (if self.transcribing(cx) { Pose::Think } else { Pose::Listen }, None, None),
            Seen::Typing => (Pose::Write, Some(Prop::Pencil), None),
            Seen::Thinking => (Pose::Think, None, None),
            Seen::Answer => {
                let Some(t) = self.turn_of(cx) else { return (Pose::Ask, None, None) };
                if matches!(t.state, TurnState::Failed { .. }) {
                    return (Pose::Fail, None, None);
                }
                if live(t).is_some() {
                    return (Pose::Ask, None, None);
                }
                if self.mouth.on() {
                    return (Pose::Speak, None, None);
                }
                if !self.unfinished(cx) {
                    return (Pose::Idle, None, None);
                }
                let step = t.acts.steps.last().map_or("", |s| s.tool.as_str());
                match step {
                    "read_web" | "web_search" => (Pose::Search, None, None),
                    s if s.contains("event") => (Pose::Think, Some(Prop::Calendar), None),
                    s if s.contains("task") => (Pose::Think, Some(Prop::Check), None),
                    "" if !t.text.is_empty() => (Pose::Speak, None, None),
                    "" => (Pose::Think, None, None),
                    _ => (Pose::Think, Some(Prop::Book), None),
                }
            }
            Seen::Done(d) => (Pose::Done, d.prop, d.prop.is_none().then_some(d.icon)),
            Seen::Several(all) => {
                let n = (self.showing.elapsed().as_millis() / 1900) as usize;
                (Pose::Done, all.get(n % all.len().max(1)).and_then(|d| d.prop), None)
            }
            Seen::Asks(a) => (Pose::Ask, a.prop, None),
            Seen::Draft { .. } => (Pose::Ask, Some(Prop::Plane), None),
            Seen::Found(_) => (Pose::Done, Some(Prop::Book), None),
            Seen::Failed { .. } => (Pose::Fail, None, None),
        }
    }

    fn transcribing(&self, cx: &App) -> bool {
        self.hub.as_ref().is_some_and(|h| h.read(cx).dictation.state == DictState::Transcribing)
    }

    fn mic(&self, cx: &App) -> f32 {
        self.hub.as_ref().and_then(|h| h.read(cx).dictation.levels.last().copied()).unwrap_or(0.)
    }

    /// One step of all that moves.
    fn step(&mut self, t: &Tokens, k: f32, cx: &App) {
        let dt = self.last.elapsed().as_secs_f32().min(0.1);
        self.last = Instant::now();
        let mode = self.mode(cx);
        let (pose, prop, _) = self.acting(cx);
        if (pose, prop) != self.act {
            if pose != self.act.0 {
                self.rig.to(pose, true);
                self.showing = Instant::now();
            }
            self.rig.take(prop);
            self.act = (pose, prop);
        }
        self.age += dt;
        if let Some(g) = &mut self.going {
            *g += dt;
        }
        let now = self.age;
        let aim = match mode {
            Mode::Listen => 0.25 + 0.75 * self.mic(cx),
            Mode::Speak => 0.35 + 0.4 * ((6.4 * now).sin() * (1.7 * now).cos()).abs(),
            Mode::Think => 0.4,
            Mode::Rest => 0.05,
        };
        let room = (FULL * k - self.bar.get()).max(0.);
        let goal = self.want.get().min(room);
        let ring = if mode == Mode::Rest { 0. } else { 1. };
        if t.reduce_motion {
            self.rig.settle();
            (self.level, self.ring, self.high) = (aim.min(0.4), ring, goal);
            return;
        }
        let near = |v: &mut f32, to: f32, pace: f32| *v += (to - *v) * (1. - (-dt * pace).exp());
        near(&mut self.level, aim, 9.);
        near(&mut self.ring, ring, 8.);
        near(&mut self.high, goal, 11.);
        if (self.high - goal).abs() < 0.5 {
            self.high = goal;
        }
        self.turned = (self.turned + dt / if mode == Mode::Think { 1.5 } else { 5. }).fract();
        self.rig.step(dt, self.level);
    }

    /// The next picture, or the end.
    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ticking = false;
        if self.going.is_some_and(|g| g > 0.2 || tokens(cx).reduce_motion) {
            if let (Some(h), Some(t)) = (&self.hub, self.turn) {
                h.update(cx, |h, _| h.leave_apart(Some(t)));
            }
            window.remove_window();
            return;
        }
        cx.notify();
    }

    fn schedule(&mut self, still: bool, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.ticking, true) {
            return;
        }
        let me = cx.entity().downgrade();
        if still && self.going.is_none() {
            // Only the clocks, and where the pointer is.
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                this.update_in(cx, |this, window, cx| this.tick(window, cx)).ok();
            })
            .detach();
        } else {
            window.on_next_frame(move |window, cx| drop(me.update(cx, |this, cx| this.tick(window, cx))));
        }
    }

    fn picture(&mut self, i: usize, img: Option<RenderImage>, window: &mut Window) -> Option<Arc<RenderImage>> {
        if let Some(old) = std::mem::replace(&mut self.pics[i], img.map(Arc::new)) {
            let _ = window.drop_image(old);
        }
        self.pics[i].clone()
    }

    // -- the bar

    fn bar(&mut self, t: &Tokens, k: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let seen = self.brain.seen.clone();
        let by_saying = self.brain.known.by_saying;
        let speaking = self.mouth.on();
        // What is there instead of the box to write in.
        let two: Option<(String, Option<String>)> = match &seen {
            Seen::Listening if self.transcribing(cx) => Some((tr!("assist-pc-moment"), None)),
            Seen::Listening => Some((tr!("assist-pc-listening"), None)),
            Seen::Thinking => Some((self.brain.words.clone(), Some(if self.waiting.is_some() { tr!("assist-pc-elsewhere") } else { tr!("assist-pc-moment") }))),
            Seen::Answer if self.working(cx) => {
                let step = match self.turn_of(cx).map(|t| &t.state) {
                    _ if self.copied.is_some() => tr!("assist-pc-reading-copied"),
                    Some(TurnState::Working(s)) if !s.is_empty() => s.clone(),
                    _ => tr!("assist-pc-moment"),
                };
                Some((self.brain.words.clone(), Some(step)))
            }
            Seen::Done(d) => match d.until {
                Some(at) => Some((bells::left(at), Some(d.title.clone()))),
                None => Some((d.title.clone(), d.sub.clone())),
            },
            Seen::Failed { why, .. } => Some((why.clone(), None)),
            _ => None,
        };
        let hint = match &seen {
            Seen::Idle if self.brain.words.is_empty() => tr!("assist-pc-hint"),
            Seen::Asks(Asks { hint: Some(h), .. }) => h.clone(),
            Seen::Draft { .. } if !by_saying => tr!("assist-press"),
            Seen::Draft { again: true, .. } => tr!("assist-yes-or-no"),
            Seen::Draft { .. } => tr!("assist-open-ask"),
            Seen::Answer if self.brain.by_button() => tr!("assist-by-button"),
            Seen::Answer if self.turn_of(cx).is_some_and(|t| live(t).is_some()) || self.consent => tr!("assist-say-or-tap"),
            Seen::Answer if speaking => tr!("assist-tap-hush"),
            _ => tr!("assist-ask-else"),
        };
        if self.hint != hint {
            self.hint = hint.clone();
            self.input.update(cx, |i, cx| i.set_placeholder(&hint, cx));
        }
        let failed = matches!(seen, Seen::Failed { .. });
        let (one_size, two_size) = (px(16. * k), px(12.5 * k));
        let middle = match two {
            Some((a, b)) => div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().text_size(if failed { px(14.5 * k) } else { one_size }).line_height(relative(1.3)).text_color(t.text_strong).when(!failed, |d| d.truncate()).when(failed, |d| d.line_clamp(2)).child(a))
                .children(b.map(|b| div().truncate().text_size(two_size).text_color(t.text_muted).child(b)))
                // (it goes on having the keyboard: to write is to begin again)
                .child(div().absolute().size(px(1.)).overflow_hidden().opacity(0.).child(self.input.clone())),
            None => div().flex_1().min_w_0().py(px(8. * k)).text_size(one_size).child(self.input.clone()),
        };
        let mut row = div().flex().items_center().gap(px(4. * k)).min_h(px(BAR * k)).pl(px(TEXT * k)).pr(px(9. * k)).child(middle);
        let me = cx.entity().downgrade();
        let mic = |quiet: bool| self.round("assist-mic", IconName::Mic, tr!("assist-pc-speak"), !quiet, t, k).on_mouse_down(
            gpui::MouseButton::Left,
            {
                let me = me.clone();
                move |_, _, cx| {
                    me.update(cx, |this, cx| {
                        this.held = Some(Instant::now());
                        // (somebody is there)
                        this.doubt = false;
                        this.listen(cx)
                    })
                    .ok();
                }
            },
        );
        row = match &seen {
            Seen::Typing => row.child(self.round("assist-go", IconName::ArrowUp, tr!("assist-send"), true, t, k).on_click(cx.listener(|this, _, window, cx| this.send(window, cx)))),
            Seen::Listening if self.transcribing(cx) => row.child(self.round("assist-x", IconName::X, tr!("assist-pc-close"), false, t, k).on_click(cx.listener(|this, _, _, cx| {
                this.stop_hearing(cx);
                this.brain.quiet();
                cx.notify();
            }))),
            Seen::Listening => row.child(self.loud(t, k, cx)).child(self.round("assist-over", IconName::Check, tr!("assist-send"), true, t, k).on_click(cx.listener(|this, _, _, cx| this.enough(cx)))),
            Seen::Thinking | Seen::Answer if seen == Seen::Thinking || (self.unfinished(cx) && !speaking && self.turn_of(cx).is_some_and(|t| live(t).is_none())) => {
                row.child(self.round("assist-x", IconName::X, tr!("assist-pc-close"), false, t, k).on_click(cx.listener(|this, _, _, cx| {
                    this.waiting = None;
                    if this.unfinished(cx) {
                        this.with_hub(cx, |h, cx| h.cancel(cx));
                    }
                    this.brain.rest();
                    this.brain.out.clear();
                    cx.notify();
                })))
            }
            Seen::Answer if speaking => row.child(self.round("assist-hush", IconName::VolumeX, tr!("assist-hush"), true, t, k).on_click(cx.listener(|this, _, _, cx| {
                this.mouth.hush();
                this.after = None;
                cx.notify();
            }))),
            Seen::Done(d) => match &d.undo {
                Some((name, act)) => row.child(self.small("assist-undo", name.clone(), false, act.clone(), t, k, cx)),
                None => row.child(mic(true)),
            },
            Seen::Asks(Asks { says: Some(says), deeds, .. }) if self.short_ask() => {
                // «¿Apagar el equipo?», in the same line.
                let line = div().flex_1().min_w_0().text_size(one_size).line_height(relative(1.25)).text_color(t.text_strong).child(says.clone());
                let mut row = div().flex().items_center().gap(px(6. * k)).min_h(px(BAR * k)).pl(px(TEXT * k)).pr(px(10. * k)).child(line);
                row = row.child(div().absolute().size(px(1.)).overflow_hidden().opacity(0.).child(self.input.clone()));
                for (i, d) in deeds.iter().enumerate() {
                    row = row.child(self.small(SharedString::from(format!("assist-deed-{i}")), d.name.clone(), d.main, d.act.clone(), t, k, cx));
                }
                row
            }
            Seen::Failed { .. } => row.child(mic(true)),
            _ => row.child(mic(false)),
        };
        let _ = window;
        measured(row, self.bar.clone())
    }

    /// A question of the bar itself: it does not grow. (Before something heard goes out, the words are seen.)
    fn short_ask(&self) -> bool {
        matches!(&self.brain.seen, Seen::Asks(a) if a.ways.is_empty() && a.item.is_none() && !a.deeds.is_empty()) && !self.brain.unsure()
    }

    fn enough(&mut self, cx: &mut Context<Self>) {
        self.with_hub(cx, |h, cx| {
            if h.dictation.listening() {
                h.dictation_toggle(Surface::Panel, cx)
            }
        });
        cx.notify();
    }

    fn round(&self, id: &'static str, icon: IconName, name: String, main: bool, t: &Tokens, k: f32) -> Tap {
        let (bg, fg, over) = if main { (t.accent, t.on_accent, t.accent_highlight) } else { (t.accent.opacity(0.), t.text_muted, t.surface_raised) };
        let over = if main { folio_ui::motion::blend(t.accent, t.text_strong, 0.1) } else { over };
        tap(id)
            .flex_none()
            .size(px(44. * k))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(bg)
            .cursor_pointer()
            .hover(move |s| s.bg(over))
            .tooltip(Tooltip::text(name))
            .child(Icon::new(icon).size(px(20. * k)).color(fg))
    }

    #[allow(clippy::too_many_arguments)]
    fn small(&self, id: impl Into<ElementId>, name: String, main: bool, act: Act, t: &Tokens, k: f32, cx: &mut Context<Self>) -> AnyElement {
        let (bg, fg) = if main { (t.accent, t.on_accent) } else { (t.chip, t.text_strong) };
        let over = folio_ui::motion::blend(bg, t.text_strong, 0.1);
        tap(id)
            .flex_none()
            .h(px(40. * k))
            .px(px(15. * k))
            .rounded(px(20. * k))
            .flex()
            .items_center()
            .bg(bg)
            .cursor_pointer()
            .hover(move |s| s.bg(over))
            .text_size(px(14. * k))
            .font_weight(FontWeight::MEDIUM)
            .text_color(fg)
            .child(name)
            .on_click(cx.listener(move |this, _, window, cx| this.press(act.clone(), window, cx)))
            .into_any_element()
    }

    pub(super) fn press(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        self.mouth.hush();
        self.after = None;
        self.know(cx);
        self.brain.act(act);
        self.run(window, cx);
    }

    /// How loud: seven bars, the middle ones taller.
    fn loud(&self, t: &Tokens, k: f32, cx: &App) -> AnyElement {
        let now = self.mic(cx);
        let mut row = div().flex_none().flex().items_center().gap(px(3. * k)).h(px(36. * k)).mr(px(8. * k));
        for i in -4i32..=4 {
            let mid = 1. - i.abs() as f32 / 5.5;
            let own = if i % 2 == 0 { 1. } else { 0.62 };
            row = row.child(div().w(px(3. * k)).h(px((4. + 26. * now * mid * own) * k)).rounded_full().bg(t.accent));
        }
        row.into_any_element()
    }

    // -- over the bar

    fn body(&mut self, t: &Tokens, k: f32, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let body = self.brain.body().cloned();
        if body != self.was {
            self.epoch += 1;
            self.was = body.clone();
        }
        let e = self.epoch;
        let col = || div().w_full().flex().flex_col().px(px(20. * k)).pt(px(22. * k)).pb(px(8. * k));
        let el = match body? {
            Seen::Answer => return self.answer(t, k, window, cx),
            Seen::Asks(_) if self.short_ask() && self.brain.seen.tall() => return None,
            Seen::Asks(a) => {
                let mut c = col().child(self.you(t, k)).children(a.says.map(|s| self.enter(self.says(s, t, k), "says", e, 1, t)));
                if let Some(d) = a.item {
                    c = c.child(self.enter(self.line(&d, t, k), "item", e, 2, t));
                }
                for (i, w) in a.ways.iter().enumerate() {
                    c = c.child(self.enter(self.way(i, w, i + 1 < a.ways.len(), t, k, cx), "way", e, i + 2, t));
                }
                if !a.deeds.is_empty() {
                    c = c.child(self.enter(self.deeds(&a.deeds, t, k, cx), "deeds", e, 3, t));
                }
                c
            }
            Seen::Found(w) => {
                let mut c = col().child(self.you(t, k));
                for (i, w1) in w.iter().enumerate() {
                    c = c.child(self.enter(self.way(i, w1, i + 1 < w.len(), t, k, cx), "way", e, i + 1, t));
                }
                c.child(self.enter(place_line(IconName::ShieldCheck, tr!("quillui-chat-egress-local"), t.accent, t, k), "where", e, w.len() + 1, t))
            }
            Seen::Several(all) => {
                let mut c = col().child(self.you(t, k));
                for (i, d) in all.iter().enumerate() {
                    let undo = d.undo.as_ref().map(|(name, act)| self.small(SharedString::from(format!("assist-undo-{e}-{i}")), name.clone(), false, act.clone(), t, k, cx));
                    let row = self.line(d, t, k).children(undo).when(i + 1 < all.len(), |r| r.border_b_1().border_color(t.border_subtle));
                    c = c.child(self.enter(row, "line", e, i + 1, t));
                }
                c
            }
            Seen::Draft { it, .. } => col().child(self.you(t, k)).child(self.enter(self.draft(&it, t, k, cx), "draft", e, 1, t)),
            Seen::Failed { ways, deed, .. } => {
                let mut c = col();
                for (i, w) in ways.iter().enumerate() {
                    c = c.child(self.enter(self.way(i, w, i + 1 < ways.len(), t, k, cx), "way", e, i, t));
                }
                match deed {
                    Some(d) => c.child(self.enter(self.deeds(&[d], t, k, cx), "deeds", e, 0, t)),
                    None => c,
                }
            }
            _ => return None,
        };
        Some(el.into_any_element())
    }

    /// Its line, «Abrir con Ctrl+Alt+Espacio», the first time.
    fn offered(&self, t: &Tokens, k: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.offer || !matches!(self.brain.seen, Seen::Idle | Seen::Typing) || !crate::global_keys::available() {
            return None;
        }
        let key = crate::assist::key_of(cx);
        let said = tr!("assist-pc-offer", keys = crate::keymap::caps(&key.keys).join("+"));
        let sub = if key.on { crate::global_keys::status("quill").err() } else { None };
        let me = cx.entity().downgrade();
        let row = div()
            .w_full()
            .px(px(20. * k))
            .pt(px(16. * k))
            .pb(px(4. * k))
            .flex()
            .items_center()
            .gap(px(12. * k))
            .child(div().flex_1().min_w_0().flex().flex_col().child(div().text_size(px(14.5 * k)).text_color(t.text).child(said)).children(sub.map(|s| div().text_size(px(12.5 * k)).text_color(t.warning).child(s))))
            .child(Switch::new("assist-offer", key.on).on_change(move |on, _, cx| {
                crate::assist::set_key(on, cx);
                me.update(cx, |_, cx| cx.notify()).ok();
            }));
        Some(self.enter(row, "offer", 0, 1, t))
    }

    /// `n`: its place, each a little after the one before.
    fn enter<E: IntoElement + Styled + 'static>(&self, el: E, id: &str, epoch: usize, n: usize, t: &Tokens) -> AnyElement {
        if t.reduce_motion {
            return el.into_any_element();
        }
        let (wait, long) = (55. * n as f32, 420.);
        let id = ElementId::NamedInteger(format!("assist-{id}-{n}").into(), epoch as u64);
        el.with_animation(id, Animation::new(Duration::from_millis((wait + long) as u64)), move |e, v| {
            let p = (((wait + long) * v - wait) / long).clamp(0., 1.);
            let p = cubic_bezier(0.16, 1., 0.3, 1., p);
            e.relative().top(px(10. * (1. - p))).opacity(p)
        })
        .into_any_element()
    }

    /// What was asked.
    fn you(&self, t: &Tokens, k: f32) -> AnyElement {
        div().mb(px(8. * k)).line_clamp(3).text_size(px(14. * k)).line_height(relative(1.4)).text_color(t.text_muted).child(self.brain.words.clone()).into_any_element()
    }

    fn says(&self, s: String, t: &Tokens, k: f32) -> gpui::Div {
        div().mb(px(6. * k)).text_size(px(16.5 * k)).line_height(relative(1.5)).text_color(t.text_strong).child(s)
    }

    /// What was done, or would be.
    fn line(&self, d: &Done, t: &Tokens, k: f32) -> gpui::Div {
        let (title, sub) = match d.until {
            Some(at) => (bells::left(at), Some(d.title.clone())),
            None => (d.title.clone(), d.sub.clone()),
        };
        div()
            .flex()
            .items_center()
            .gap(px(14. * k))
            .min_h(px(54. * k))
            .child(Icon::new(d.icon).size(px(20. * k)).color(t.accent))
            .child(two_lines(title, sub, t, k))
    }

    fn way(&self, i: usize, w: &Way, more: bool, t: &Tokens, k: f32, cx: &mut Context<Self>) -> gpui::Div {
        let act = w.act.clone();
        let hover = t.surface_raised;
        let mut row = tap(SharedString::from(format!("assist-way-{}-{i}", self.epoch)))
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(14. * k))
            .min_h(px(54. * k))
            .px(px(10. * k))
            .rounded(px(12. * k))
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .child(Icon::new(w.icon).size(px(20. * k)).color(t.text_secondary))
            .child(two_lines(w.title.clone(), w.sub.clone(), t, k))
            .on_click(cx.listener(move |this, _, window, cx| this.press(act.clone(), window, cx)));
        if let Act::Out(Hand::File(p)) = &w.act {
            let p = p.clone();
            let over = t.chip;
            row = row.child(
                tap(SharedString::from(format!("assist-folder-{}-{i}", self.epoch)))
                    .flex_none()
                    .size(px(34. * k))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(over))
                    .tooltip(Tooltip::text(tr!("assist-pc-show-folder")))
                    .child(Icon::new(IconName::Folder).size(px(17. * k)).color(t.text_muted))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.press(Act::Out(Hand::Folder(p.clone())), window, cx)
                    })),
            );
        }
        // (the line under it is as wide as the words, not as what lights up under the pointer)
        div().mx(px(-10. * k)).relative().flex().child(row).when(more, |d| d.child(div().absolute().bottom_0().left(px(10. * k)).right(px(10. * k)).h(px(1.)).bg(t.border_subtle)))
    }

    fn deeds(&self, all: &[Deed], t: &Tokens, k: f32, cx: &mut Context<Self>) -> gpui::Div {
        let mut row = div().flex().flex_wrap().justify_end().gap(px(8. * k)).pt(px(12. * k)).pb(px(6. * k));
        for (i, d) in all.iter().enumerate() {
            row = row.child(self.small(SharedString::from(format!("assist-do-{}-{i}", self.epoch)), d.name.clone(), d.main, d.act.clone(), t, k, cx));
        }
        row
    }

    fn draft(&self, l: &Letter, t: &Tokens, k: f32, cx: &mut Context<Self>) -> gpui::Div {
        let via = l.by.name();
        let bubble = div()
            .max_w(relative(0.86))
            .px(px(15. * k))
            .py(px(10. * k))
            .rounded_t(px(20. * k))
            .rounded_bl(px(20. * k))
            .rounded_br(px(5. * k))
            .bg(t.accent)
            .text_color(t.on_accent)
            .text_size(px(16. * k))
            .line_height(relative(1.45))
            .child(l.text.clone());
        // As it goes, with its country: a wrong one is put right by pressing it.
        let number = l.number.as_ref().map(|n| {
            let (fg, over) = (t.text_secondary, t.chip);
            tap("assist-number")
                .flex_none()
                .px(px(8. * k))
                .py(px(3. * k))
                .rounded(px(10. * k))
                .cursor_pointer()
                .hover(move |s| s.bg(over))
                .text_color(fg)
                .tooltip(Tooltip::text(tr!("assist-change")))
                .child(crate::assist::brain::grouped(n))
                .on_click(cx.listener(|this, _, window, cx| this.press(Act::Number, window, cx)))
        });
        div()
            .flex()
            .flex_col()
            .child(div().flex().items_center().gap(px(8. * k)).text_size(px(13.5 * k)).text_color(t.text_muted).child(Icon::new(l.by.icon()).size(px(16. * k)).color(t.accent)).child(div().flex_1().min_w_0().truncate().child(tr!("assist-for", name = l.who.as_str(), via = via.as_str()))).children(number))
            .child(div().w_full().flex().justify_end().pt(px(12. * k)).child(bubble))
            // (where it is changed goes to a second line, that is not seen, when there is no room for it)
            .children(l.fresh.then(|| {
                let line = 18. * k;
                let one = |s: String| div().max_w_full().h(px(line)).truncate().child(s);
                div()
                    .mt(px(10. * k))
                    .h(px(line))
                    .overflow_hidden()
                    .flex()
                    .flex_wrap()
                    .content_start()
                    .gap_x(px(5. * k))
                    .text_size(px(12.5 * k))
                    .line_height(px(line))
                    .text_color(t.text_faint)
                    .child(one(tr!("assist-always-by", name = l.who.as_str(), via = via.as_str())))
                    .child(one(tr!("assist-pc-always-where")))
            }))
            .child({
                let go = if l.by == crate::assist::brain::By::Copy { tr!("assist-pc-copy") } else { tr!("assist-open-via", via = via.as_str()) };
                self.deeds(&[Deed { name: tr!("assist-change"), act: Act::Change, main: false }, Deed { name: go, act: Act::Send, main: true }], t, k, cx)
            })
    }

    // -- Quill's answer

    fn answer(&mut self, t: &Tokens, k: f32, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let e = self.epoch;
        let col = div().w_full().flex().flex_col().px(px(20. * k)).pt(px(22. * k)).pb(px(8. * k)).child(self.you(t, k));
        let col = match &self.copied {
            // What goes with the question is seen.
            Some(c) => col.child(
                div()
                    .mb(px(10. * k))
                    .px(px(12. * k))
                    .py(px(8. * k))
                    .rounded(px(12. * k))
                    .bg(t.chip)
                    .flex()
                    .gap(px(10. * k))
                    .child(div().pt(px(2. * k)).child(Icon::new(IconName::ClipboardPaste).size(px(15. * k)).color(t.text_faint)))
                    .child(div().flex_1().min_w_0().line_clamp(2).text_size(px(13. * k)).line_height(relative(1.4)).text_color(t.text_muted).child(c.clone())),
            ),
            None => col,
        };
        if self.consent {
            return Some(self.allow(col, t, k, cx)?.into_any_element());
        }
        let turn = self.turn_of(cx)?.clone();
        if self.working(cx) {
            return None;
        }
        let lit = self.mouth.on().then_some(self.mouth.lit).flatten();
        let paras = answer_text::parse(&turn.text);
        let over = !self.unfinished(cx);
        let mut col = col;
        let big = paras.first().filter(|p| crate::assist::voice::is_heading(p) && p.text.chars().count() <= 22 && (paras.len() > 1 || !over)).is_some();
        for (i, p) in paras.iter().enumerate() {
            let from = match lit {
                Some((at, _)) if i < at => p.text.len(),
                Some((at, b)) if i == at => b.min(p.text.len()),
                Some(_) => 0,
                None => p.text.len(),
            };
            let el = if i == 0 && big {
                div().pt(px(2. * k)).pb(px(8. * k)).font_family(t.serif.clone()).font_weight(FontWeight::SEMIBOLD).text_size(px(34. * k)).line_height(relative(1.12)).text_color(t.text_strong).child(p.text.clone())
            } else if let Some((at, rest)) = hour_of(p) {
                let last = paras.get(i + 1).and_then(hour_of).is_none();
                div()
                    .flex()
                    .items_center()
                    .min_h(px(54. * k))
                    .when(!last, |d| d.border_b_1().border_color(t.border_subtle))
                    .child(div().flex_none().w(px(58. * k)).text_size(px(15. * k)).font_weight(FontWeight::MEDIUM).text_color(t.accent).child(at.to_string()))
                    .child(div().flex_1().min_w_0().py(px(8. * k)).text_size(px(16. * k)).line_height(relative(1.35)).text_color(t.text_strong).child(plain(p, rest)))
            } else {
                let text = words(p, from, t);
                let d = div().pb(px(6. * k)).text_size(px(16.5 * k)).line_height(relative(1.5)).text_color(t.text_strong);
                match &p.kind {
                    ParaKind::Text => d.child(text),
                    ParaKind::Heading => d.font_weight(FontWeight::SEMIBOLD).child(text),
                    ParaKind::Bullet => d.flex().gap(px(9. * k)).child(div().flex_none().text_color(t.accent).child("•")).child(div().flex_1().min_w_0().child(text)),
                    ParaKind::Numbered(n) => d.flex().gap(px(9. * k)).child(div().flex_none().text_color(t.accent).child(format!("{n}."))).child(div().flex_1().min_w_0().child(text)),
                }
            };
            col = col.child(self.enter(el, "para", e, i.min(6) + 1, t));
        }
        if let TurnState::Failed { message, .. } = &turn.state {
            col = col.child(self.enter(self.says(message.clone(), t, k), "trouble", e, 1, t));
        }
        // A card waits: the one of Folio.
        if let Some(step) = turn.acts.steps.iter().find(|s| s.card.as_ref().is_some_and(|c| c.live.is_some())) {
            let card = step.card.as_ref().and_then(|c| c.live.as_ref()).cloned();
            let me = cx.entity().downgrade();
            let on: permission_card::OnAnswer = Rc::new(move |d, _, cx| drop(me.update(cx, |this, cx| this.answer_card(d, cx))));
            if let Some(c) = card {
                let id = format!("assist-card-{}", step.call_id);
                col = col.child(div().pt(px(6. * k)).pb(px(8. * k)).child(match &c.body {
                    LiveBody::Plan(p) => permission_card::permission_card(&id, p, &c.opts, t, on),
                    LiveBody::External(a) => permission_card::external_card(&id, a, &c.opts, t, on),
                    LiveBody::Web(a) => permission_card::web_card(&id, a, t, on),
                }));
            }
        }
        for (i, c) in turn.acts.changes.iter().enumerate() {
            let undone = c.state == ChangeState::Undone;
            let done = Done::new(if undone { IconName::Undo2 } else { IconName::Check }, c.summary.clone(), None);
            let done = if undone { done.sub(tr!("assist-pc-undone")) } else { done };
            let undo = (over && c.undoable && !c.busy && c.state == ChangeState::Applied)
                .then(|| self.small(SharedString::from(format!("assist-undo-{}", c.id)), tr!("assist-pc-undo"), false, Act::Undo(c.id), t, k, cx));
            let row = div().w_full().flex().items_center().gap(px(8. * k)).child(div().flex_1().min_w_0().child(self.line(&done, t, k))).children(undo.map(|u| div().flex_none().child(u)));
            col = col.child(self.enter(row, "change", e, i + 1, t));
        }
        if over {
            col = self.under(col, &turn, t, k, cx);
        }
        let _ = window;
        Some(col.into_any_element())
    }

    /// Where it came from, what can be done with it and whether it left the computer.
    fn under(&mut self, mut col: gpui::Div, turn: &UiTurn, t: &Tokens, k: f32, cx: &mut Context<Self>) -> gpui::Div {
        let e = self.epoch;
        let cites: Vec<Citation> = match &turn.state {
            TurnState::Done { citations, .. } => citations.clone(),
            _ => Vec::new(),
        };
        let mut row = div().flex().flex_wrap().gap(px(7. * k)).pt(px(10. * k));
        let mut had: Vec<(String, Option<String>)> = Vec::new();
        for c in cites {
            let web = c.source.web_url().map(str::to_string);
            let name = match &web {
                Some(u) => folio_quill::web::site(u),
                None if c.source.title.trim().is_empty() => tr!("common-untitled"),
                None => c.source.title.clone(),
            };
            let of = c.source.notebook.as_ref().map(|n| n.name.clone());
            let key = (name.clone(), of.clone());
            if had.contains(&key) || had.len() == 5 {
                continue;
            }
            let icon = match c.source.kind {
                folio_quill::SourceKind::Task => IconName::CircleCheck,
                folio_quill::SourceKind::Event => IconName::Calendar,
                folio_quill::SourceKind::Meeting => IconName::Video,
                folio_quill::SourceKind::Memory => IconName::Sparkles,
                folio_quill::SourceKind::Web => IconName::Globe,
                _ => IconName::FileText,
            };
            let id = SharedString::from(format!("assist-src-{}-{}", turn.id, had.len()));
            let chip = self.source(id, icon, name, t, k).children(of.map(|n| div().min_w_0().truncate().text_color(t.text_muted).child(n)));
            row = row.child(chip.on_click(cx.listener(move |this, _, _, cx| {
                match &web {
                    Some(u) => this.hands.link(&u.clone(), cx),
                    None => {
                        let c = c.clone();
                        this.in_folio(cx, move |h, cx| h.open_citation(&c, cx));
                    }
                }
                this.close(cx);
            })));
            had.push(key);
        }
        let done = matches!(turn.state, TurnState::Done { .. });
        if done && self.copied.is_some() {
            for (task, icon, name) in [(false, IconName::Plus, tr!("assist-pc-keep-page")), (true, IconName::CircleCheck, tr!("assist-pc-keep-task"))] {
                row = row.child(self.source(SharedString::from(format!("assist-keep-{task}")), icon, name, t, k).on_click(cx.listener(move |this, _, window, cx| this.press(Act::Keep { task }, window, cx))));
            }
        }
        row = row.child(self.source("assist-in-folio".into(), IconName::MessageSquare, tr!("assist-pc-in-folio"), t, k).on_click(cx.listener(|this, _, window, cx| this.press(Act::Out(Hand::Talk), window, cx))));
        col = col.child(self.enter(row, "sources", e, 3, t));
        if let TurnState::Done { egress, region, via, .. } = &turn.state {
            let (icon, label, color) = egress_label(egress, &Place { region: *region, via: via.clone() }, t);
            col = col.child(self.enter(place_line(icon, label, color, t, k), "where", e, 4, t));
        }
        if done && !turn.shut.is_empty() {
            col = col.child(self.enter(self.not_asked(turn, t, k, cx), "shut", e, 5, t));
        }
        col
    }

    /// The notebooks it could not look at, and why.
    fn not_asked(&self, turn: &UiTurn, t: &Tokens, k: f32, cx: &mut Context<Self>) -> gpui::Div {
        let of = |w: Why| turn.shut.iter().filter(|(_, x)| *x == w).map(|(f, _)| format!("«{}»", f.name)).collect::<Vec<_>>().join(", ");
        let line = |icon, s: String| place_line(icon, s, t.text_faint, t, k);
        let (locked, asks, failed) = (of(Why::Password), of(Why::Provider), of(Why::Failed));
        let who = self.hub.as_ref().and_then(|h| crate::quill::learn::task_kind(&h.read(cx).prefs, crate::quill::prefs::Task::Chat)).map(short_label).unwrap_or_default();
        div()
            .children((!locked.is_empty()).then(|| line(IconName::Lock, tr!("assist-pc-shut-password", names = locked.as_str()))))
            .children((!failed.is_empty()).then(|| line(IconName::TriangleAlert, tr!("assist-pc-shut-failed", names = failed.as_str()))))
            .children((!asks.is_empty()).then(|| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8. * k))
                    .child(div().flex_1().min_w_0().child(line(IconName::EyeOff, tr!("assist-pc-shut-provider", names = asks.as_str(), who = who.to_string()))))
                    .child(self.small("assist-allow-far", tr!("assist-allow"), false, Act::AllowFar, t, k, cx))
            }))
    }

    fn source(&self, id: SharedString, icon: IconName, name: String, t: &Tokens, k: f32) -> Tap {
        let over = folio_ui::motion::blend(t.chip, t.text_strong, 0.1);
        tap(id)
            .max_w(px(240. * k))
            .h(px(40. * k))
            .pl(px(12. * k))
            .pr(px(15. * k))
            .rounded(px(20. * k))
            .flex()
            .items_center()
            .gap(px(8. * k))
            .bg(t.chip)
            .cursor_pointer()
            .hover(move |s| s.bg(over))
            .text_size(px(14. * k))
            .text_color(t.text)
            .child(Icon::new(icon).size(px(16. * k)).color(t.accent))
            .child(div().min_w_0().truncate().child(name))
    }

    /// Before the first time something goes to somebody else's computer.
    fn allow(&mut self, col: gpui::Div, t: &Tokens, k: f32, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let e = self.epoch;
        let kind = self.hub.as_ref()?.read(cx).consent.as_ref()?.kind;
        let who = kind.label();
        let buttons = div()
            .flex()
            .justify_end()
            .gap(px(8. * k))
            .pt(px(12. * k))
            .pb(px(6. * k))
            .children([false, true].map(|yes| {
                let name = if yes { tr!("assist-allow") } else { tr!("assist-not-now") };
                let (bg, fg) = if yes { (t.accent, t.on_accent) } else { (t.chip, t.text_strong) };
                let over = folio_ui::motion::blend(bg, t.text_strong, 0.1);
                tap(SharedString::from(format!("assist-allow-{yes}")))
                    .h(px(40. * k))
                    .px(px(15. * k))
                    .rounded(px(20. * k))
                    .flex()
                    .items_center()
                    .bg(bg)
                    .cursor_pointer()
                    .hover(move |s| s.bg(over))
                    .text_size(px(14. * k))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(fg)
                    .child(name)
                    .on_click(cx.listener(move |this, _, _, cx| this.agree(yes, cx)))
            }));
        Some(
            col.child(self.enter(self.says(tr!("assist-pc-allow-title", name = who), t, k), "says", e, 1, t))
                .child(self.enter(div().text_size(px(14. * k)).line_height(relative(1.45)).text_color(t.text_muted).child(tr!("assist-pc-allow-sub")), "sub", e, 2, t))
                .child(self.enter(buttons, "deeds", e, 3, t)),
        )
    }
}

fn two_lines(a: String, b: Option<String>, t: &Tokens, k: f32) -> gpui::Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(div().line_clamp(2).text_size(px(16. * k)).text_color(t.text_strong).child(a))
        .children(b.map(|b| div().truncate().text_size(px(13. * k)).text_color(t.text_muted).child(b)))
}

fn place_line(icon: IconName, text: String, color: Hsla, t: &Tokens, k: f32) -> gpui::Div {
    div().flex().items_center().gap(px(6. * k)).pt(px(12. * k)).pb(px(2. * k)).text_size(px(12.5 * k)).text_color(t.text_faint).child(Icon::new(icon).size(px(14. * k)).color(color)).child(div().min_w_0().child(text))
}

/// `part` of a paragraph, without the marks of its sources: they are under it.
fn plain(p: &Para, part: &str) -> String {
    let mut s = part.to_string();
    for (r, _) in p.cites.iter().rev() {
        s = s.replace(&p.text[r.clone()], "");
    }
    s.trim_end().to_string()
}

/// A paragraph with its bold words; what has not been said yet (after `said`) waits in grey.
fn words(p: &Para, said: usize, t: &Tokens) -> StyledText {
    // The marks of the sources go: they are under the answer.
    let mut out = String::new();
    let mut at = 0;
    let mut gone: Vec<(usize, usize)> = Vec::new();
    for (r, _) in &p.cites {
        if r.start < at {
            continue;
        }
        out.push_str(p.text[at..r.start].trim_end_matches(' '));
        let cut = r.end - at - p.text[at..r.start].trim_end_matches(' ').len();
        gone.push((r.end, cut));
        at = r.end;
    }
    out.push_str(&p.text[at..]);
    let to = |i: usize| {
        let less: usize = gone.iter().filter(|(e, _)| *e <= i).map(|(_, n)| n).sum();
        let mut i = i.saturating_sub(less).min(out.len());
        while !out.is_char_boundary(i) {
            i -= 1;
        }
        i
    };
    let said = to(said);
    let mut marks: Vec<(std::ops::Range<usize>, HighlightStyle)> = Vec::new();
    let mut cuts: Vec<usize> = p.bold.iter().flat_map(|r| [to(r.start), to(r.end)]).chain([0, said, out.len()]).collect();
    cuts.sort_unstable();
    cuts.dedup();
    let bold: Vec<_> = p.bold.iter().map(|r| to(r.start)..to(r.end)).collect();
    for w in cuts.windows(2) {
        let r = w[0]..w[1];
        let heavy = bold.iter().any(|b| b.start <= r.start && r.end <= b.end);
        let waits = r.start >= said;
        if heavy || waits {
            marks.push((r, HighlightStyle { font_weight: heavy.then_some(FontWeight::SEMIBOLD), color: waits.then_some(t.text_faint), ..Default::default() }));
        }
    }
    StyledText::new(out.clone()).with_highlights(marks)
}

/// It tells its height as it is painted.
fn measured(el: impl IntoElement, to: Rc<Cell<f32>>) -> AnyElement {
    div().w_full().flex_none().relative().child(el).child(canvas(move |b, _, _| to.set(f32::from(b.size.height)), |_, _, _, _| ()).absolute().inset_0()).into_any_element()
}

fn paint(img: Option<Arc<RenderImage>>, round: Pixels) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            if let Some(img) = img {
                let _ = window.paint_image(b, b, Corners::all(round), img, 0, false);
            }
        },
    )
}

impl Render for Pill {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx).clone();
        let k = scale(&t);
        self.step(&t, k, cx);
        let dpr = window.scale_factor();
        let hues = Hues::of(t.accent);
        let (w, h) = (W * k, 300. * k);
        let view = window.viewport_size();
        let (vw, vh) = (f32::from(view.width), f32::from(view.height));

        // In and out: it comes up from the edge, opening.
        let come = if t.reduce_motion { 1. } else { cubic_bezier(0.3, 1.35, 0.45, 1., (self.age / 0.5).min(1.)) };
        let seen = if t.reduce_motion { 1. } else { (self.age / 0.16).min(1.) };
        let (away, fade) = match self.going {
            Some(g) if !t.reduce_motion => ((g / 0.2).min(1.).powi(2), 1. - (g / 0.18).min(1.)),
            _ => (0., 1.),
        };
        let wide = (CARD * k).min(vw - 2. * EDGE) * (0.5 + 0.5 * come.min(1.) - 0.12 * away);
        // (cut to its card, it stays inside its window: out of it, X11 stops painting it)
        let off = if self.clear { 130. * k * (1. - come) + 60. * k * away } else { 0. };
        let alpha = seen * fade;

        let grown = self.brain.seen.tall() || self.brain.kept.is_some();
        let body = self.body(&t, k, window, cx).or_else(|| self.offered(&t, k, cx));
        let limit = (FULL * k).min(vh - EDGE * 2.);
        if body.is_none() {
            self.want.set(0.);
        }
        let bar = self.bar(&t, k, window, cx);
        let high = self.high.min(limit - self.bar.get()).max(0.);
        let tall = high + self.bar.get().max(BAR * k) + 2. * RING;
        let round = (33. * k).min(tall / 2.);

        // The pictures: the light, the ring and him.
        let mode = self.mode(cx);
        let light = self.clear.then(|| rig::light(&hues, w, h, self.age, self.level, mode == Mode::Think, self.top)).flatten();
        let light = self.picture(0, light, window);
        let ring = if self.ring > 0.02 { rig::ring(&hues, wide, tall, self.turned, self.ring) } else { None };
        let ring = self.picture(1, ring, window);
        let him = rig::image_in(&self.rig.boxed(&hues), k * dpr);
        let him = self.picture(2, him, window);
        let badge = self.acting(cx).2;

        let x = if self.top { vw - EDGE - (CARD * k + wide) / 2. } else { (vw - wide) / 2. };
        let y = if self.top { EDGE - off } else { vh - EDGE - tall + off };
        if let Some(g) = self.grip.as_ref().filter(|_| !self.seen_active && self.age > 0. && self.age < 2.) {
            g.again();
        }
        // Nothing but the card is in the way of what is under it.
        let c = [x, y, wide, tall].map(|v| (v * dpr).round() as i32);
        let c = (c[0], c[1], c[2], c[3]);
        if c != self.cut {
            self.cut = c;
            let r = (round * dpr) as i32;
            match &self.grip {
                Some(g) if self.clear => g.reach(c, r),
                Some(g) => g.cut(c, r),
                // (Wayland)
                None => window.set_input_region(Some(&[gpui::Bounds::new(point(px(x), px(y)), gpui::size(px(wide), px(tall)))])),
            }
        }
        if let Some(g) = &self.grip {
            g.follow(c);
        }
        self.schedule(t.reduce_motion, window, cx);

        let (surface, edge) = (t.surface_raised.blend(t.surface.opacity(1.)), t.border);
        let shade = self.clear.then(|| vec![BoxShadow { color: gpui::black().opacity(if t.appearance == folio_ui::Appearance::Dark { 0.55 } else { 0.22 }), offset: point(px(0.), px(14. * k)), blur_radius: px(44. * k), spread_radius: px(-8. * k), inset: false }]);
        let card = div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(wide))
            .h(px(tall))
            .occlude()
            // What is written is always for the bar, whatever was pressed; and Esc closes with the keyboard on any button.
            .capture_any_mouse_up(cx.listener(|this, _, window, cx| this.input.update(cx, |i, cx| i.focus(window, cx))))
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" {
                    this.close(cx);
                }
            }))
            .rounded(px(round))
            .bg(edge)
            .when_some(shade, |d, s| d.shadow(s))
            .child(paint(ring, px(round)).absolute().inset_0())
            .child(
                div()
                    .absolute()
                    .inset(px(RING))
                    .rounded(px(round - RING))
                    .bg(surface)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .justify_end()
                    .child(
                        div()
                            .id("assist-body")
                            .w_full()
                            .h(px(high))
                            .flex_none()
                            .flex()
                            .flex_col()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .children(body.map(|b| measured(b, self.want.clone()))),
                    )
                    .child(bar),
            )
            // It only goes when it is told to.
            .children((grown && high > 40. * k).then(|| {
                let over = t.surface_raised;
                tap("assist-close")
                    .absolute()
                    .top(px(8. * k))
                    .right(px(9. * k))
                    .size(px(26. * k))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(over))
                    .tooltip(Tooltip::text(tr!("assist-pc-close")))
                    .child(Icon::new(IconName::X).size(px(15. * k)).color(t.text_faint))
                    .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
            }))
            // Always in the same box, inside the bar: nothing moves beside him and nothing over the bar is covered.
            .child({
                div()
                    .absolute()
                    .left(px(HIM * k + RING))
                    .bottom(px((BAR - rig::BOX.1) / 2. * k + RING))
                    .w(px(rig::BOX.0 * k))
                    .h(px(rig::BOX.1 * k))
                    .child(paint(him, px(0.)).absolute().inset_0())
                    .children(badge.map(|i| {
                        div()
                            .absolute()
                            .left(px(46. * k))
                            .bottom(px(3. * k))
                            .size(px(23. * k))
                            .rounded_full()
                            .bg(t.accent)
                            .border_2()
                            .border_color(surface)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::new(i).size(px(12. * k)).color(t.on_accent))
                    }))
            });
        let glow = div().absolute().left(px(if self.top { vw - EDGE - CARD * k / 2. - w / 2. } else { (vw - w) / 2. })).when(!self.top, |d| d.bottom_0()).when(self.top, |d| d.top_0()).w(px(w)).h(px(h)).child(paint(light, px(0.)).size_full());
        div()
            .size_full()
            .relative()
            .font_family(t.sans.clone())
            .text_color(t.text)
            .when(!self.clear, |d| d.bg(edge))
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| {
                if this.idle(cx) {
                    this.close(cx)
                }
            }))
            .capture_any_mouse_up(cx.listener(|this, _, _, cx| {
                // Held while speaking: letting go is the end of it.
                if this.held.take().is_some_and(|h| h.elapsed() > Duration::from_millis(500)) && this.brain.seen == Seen::Listening {
                    this.enough(cx);
                }
            }))
            .opacity(alpha)
            .child(glow)
            .child(card)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_hour_at_the_beginning_of_a_line() {
        let p = answer_text::parse("Dos cosas:\n- 11:00 — Reunión de equipo\n- **17.30** Dentista [2]\n- 11 personas\n- 25:00 nada");
        let all: Vec<_> = p.iter().map(hour_of).collect();
        assert_eq!(all[1], Some(("11:00", "Reunión de equipo")));
        assert_eq!(all[2].map(|(a, r)| (a, plain(&p[2], r))), Some(("17.30", "Dentista".to_string())));
        assert_eq!((all[0], all[3], all[4]), (None, None, None));
    }
}
