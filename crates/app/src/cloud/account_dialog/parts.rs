//! Pieces the account dialogs share.

use web_time::Duration;

use folio_i18n::tr;
use folio_ui::forms::StrengthMeter;
use folio_ui::motion::{Edge, anim, replay_id, shake, slide_in};
use folio_ui::prelude::*;
use folio_ui::tokens;
use gpui::prelude::*;
use gpui::{AnimationExt as _, AnyElement, App, Bounds, ClickEvent, ElementInputHandler, Entity, Focusable as _, FontWeight, Hsla, MouseButton, PathBuilder, Pixels, SharedString, Window, canvas, div, point, px, relative};
use zeroize::Zeroizing;

use crate::field::TextField;
use crate::strength::{MIN_LEN, requirements, strength};

/// Letters and digits of a recovery key, and of the code between two computers.
pub const KEY_CHARS: usize = 32;
pub const LINK_CHARS: usize = 12;
/// Digits of the mailed code.
pub const CODE_DIGITS: usize = 8;

/// Something that can be an address: the server and its mail say the rest.
pub fn is_email(s: &str) -> bool {
    let s = s.trim();
    let Some((user, host)) = s.split_once('@') else { return false };
    !user.is_empty()
        && !s.chars().any(|c| c.is_whitespace() || c.is_control())
        && !host.contains('@')
        && host.rsplit_once('.').is_some_and(|(name, tld)| !name.is_empty() && !name.starts_with('.') && !name.ends_with('.') && tld.chars().count() >= 2)
}

/// How this computer is called in the account's list of devices.
pub fn device_label() -> String {
    let named = ["COMPUTERNAME", "HOSTNAME"].iter().find_map(|v| std::env::var(v).ok()).or_else(|| folio_store::fs::read_to_string("/etc/hostname").ok());
    #[cfg(target_arch = "wasm32")]
    let named = named.or_else(|| crate::web::browser().map(|b| format!("Folio Web ({b})")));
    let named = named.map(|n| n.trim().chars().filter(|c| !c.is_control()).take(60).collect::<String>()).filter(|n| !n.is_empty());
    named.unwrap_or_else(|| crate::wording::system_name().to_string())
}

/// The window for the system's passkey dialog (Windows needs it; 0 elsewhere).
pub fn passkey_window(window: &Window) -> isize {
    if cfg!(windows) { crate::shell::hwnd_of(window) } else { 0 }
}

/// A copy of a secret field's text, wiped when dropped.
pub fn secret(f: &Entity<TextField>, cx: &App) -> Zeroizing<String> {
    Zeroizing::new(f.read(cx).value().to_string())
}

pub fn label(s: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    let t = tokens(cx);
    div().text_size(t.text_sm).font_weight(FontWeight::MEDIUM).text_color(t.text_secondary).child(s.into())
}

pub fn note(s: impl Into<SharedString>, cx: &App) -> gpui::Div {
    let t = tokens(cx);
    div().text_size(t.text_xs).line_height(relative(t.line_normal)).text_color(t.text_faint).child(s.into())
}

fn line(id: &'static str, icon: IconName, ink: Hsla, tint: Hsla, s: SharedString, cx: &App) -> AnyElement {
    let t = tokens(cx);
    let row = div()
        .flex()
        .items_center()
        .gap(t.space_1_5)
        .text_size(t.text_sm)
        .text_color(ink)
        .child(Icon::new(icon).size(t.icon_sm).color(tint))
        .child(div().flex_1().min_w_0().child(s));
    slide_in(row, id, t, Edge::Top, px(4.), t.motion_base).into_any_element()
}

pub fn error(s: SharedString, cx: &App) -> AnyElement {
    let t = tokens(cx);
    line("acct-error", IconName::CircleAlert, t.danger_text, t.danger, s, cx)
}

pub fn good(s: impl Into<SharedString>, cx: &App) -> AnyElement {
    let t = tokens(cx);
    line("acct-good", IconName::CircleCheck, t.accent_text, t.accent, s.into(), cx)
}

/// Under the cells of the code.
pub fn centred(e: AnyElement) -> AnyElement {
    div().flex().justify_center().child(e).into_any_element()
}

/// «Paso 2 de 5», at the left of the buttons.
pub fn step_note(n: i64, total: i64, cx: &App) -> impl IntoElement {
    let t = tokens(cx);
    div().flex_1().flex().items_center().text_size(t.text_xs).text_color(t.text_faint).whitespace_nowrap().child(tr!("cloud-acct-step", n = n, total = total))
}

/// Pushes what comes before it to the left of the row of buttons.
pub fn gap() -> impl IntoElement {
    div().flex_1()
}

/// A text that is a button.
pub fn link(id: &'static str, s: impl Into<SharedString>, off: bool, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Button {
    Button::new(id, s).ghost().sm().disabled(off).on_click(f)
}

/// A line with a spinner: something is awaited.
pub fn waiting(s: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    let t = tokens(cx);
    div()
        .flex()
        .items_center()
        .gap(t.space_2)
        .text_size(t.text_md)
        .text_color(t.text_secondary)
        .child(Icon::new(IconName::LoaderCircle).size(t.icon_md).color(t.accent).spin(true))
        .child(s.into())
}

/// The new password: its field, how strong it is, its repetition and whether they differ.
pub fn new_password(first: SharedString, pw: &Entity<TextField>, again: &Entity<TextField>, cx: &App) -> Vec<AnyElement> {
    let (a, b) = (secret(pw, cx), secret(again, cx));
    let s = strength(&a);
    let mut out = vec![
        label(first, cx).into_any_element(),
        pw.clone().into_any_element(),
        StrengthMeter::new("acct-meter", s.level(), s.label()).into_any_element(),
        label(tr!("cloud-acct-pw-repeat"), cx).into_any_element(),
        again.clone().into_any_element(),
    ];
    if differ(&a, &b) {
        out.push(error(tr!("cloud-acct-pw-mismatch").into(), cx));
    }
    out
}

/// The repetition is as long as the password and is not it (while it is being typed, nothing is said).
fn differ(a: &str, b: &str) -> bool {
    !b.is_empty() && a != b && b.chars().count() >= a.chars().count()
}

pub fn new_password_ok(pw: &Entity<TextField>, again: &Entity<TextField>, cx: &App) -> bool {
    debug_assert_eq!(MIN_LEN, 10, "the texts say how many");
    requirements(pw.read(cx).value(), again.read(cx).value()).ok()
}

/// The mailed code in eight cells. What is typed or pasted goes to `field`, which is drawn nowhere.
pub fn code_cells(field: &Entity<TextField>, bad: usize, off: bool, window: &mut Window, cx: &mut App) -> AnyElement {
    let t = tokens(cx).clone();
    let f = field.read(cx);
    let digits: Vec<char> = f.value().chars().collect();
    let (focused, wrong) = (f.has_focus(window), f.is_invalid());
    let gap = if t.phone.is_some() { t.space_1 } else { t.space_1_5 };
    let mut row = div().relative().w_full().flex().items_center().justify_center().gap(gap).py(t.space_1).cursor_text().when(off, |d| d.opacity(0.6));
    for i in 0..CODE_DIGITS {
        if i == CODE_DIGITS / 2 {
            row = row.child(div().flex_none().w(t.space_2_5).h(px(2.)).rounded(t.radius_full).bg(t.border_strong));
        }
        let here = focused && !wrong && i == digits.len();
        let border = if wrong {
            t.danger
        } else if here {
            t.accent
        } else {
            t.border
        };
        let border = folio_ui::motion::fade_color(("acct-code-border", i), &t, border, window, cx);
        let cell = div().flex_1().min_w_0().max_w(px(44.)).h(px(48.)).flex().items_center().justify_center().rounded(t.radius_md).bg(t.surface).border_1().border_color(border);
        row = row.child(match digits.get(i) {
            Some(c) => cell.child(slide_in(
                div().font_family(t.mono.clone()).text_size(px(20.)).font_weight(FontWeight::BOLD).text_color(t.text_strong).child(c.to_string()),
                ("acct-code-digit", i),
                &t,
                Edge::Bottom,
                px(4.),
                t.motion_base,
            )),
            None => cell.when(here && !off, |d| d.child(div().w(px(1.)).h(px(20.)).bg(t.accent))),
        });
    }
    let (to, held, keys, focus) = (field.clone(), field.clone(), field.clone(), field.read(cx).focus_handle(cx));
    let row = row
        .child(div().absolute().top_0().left_0().size(px(1.)).overflow_hidden().opacity(0.).child(field.clone()))
        .child(
            // Over the cells, and the place of the text for the system: without it a phone does not bring its keyboard
            // back when they are touched. (Preventing the default would say that the touch was for something else.)
            canvas(|_, _, _| (), move |b, _, window, cx| window.handle_input(&focus, ElementInputHandler::new(b, keys.clone()), cx)).absolute().size_full(),
        )
        .child(
            div()
                .absolute()
                .size_full()
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    crate::fingers::keyboard(window);
                    to.update(cx, |f, cx| f.focus(window, cx));
                    // The dialog behind it would take the keyboard.
                    cx.stop_propagation();
                })
                .on_mouse_down(MouseButton::Right, move |ev, window, cx| {
                    held.update(cx, |f, cx| f.focus(window, cx));
                    cx.stop_propagation();
                    crate::text_menu::open(ev.position, crate::text_menu::Can { selected: false, write: !off, all: false }, cx);
                }),
        );
    let hand = t.phone.is_some() || folio_ui::touch::active();
    let row = div().w_full().flex().flex_col().items_center().gap(t.space_2).child(row).children((hand && !off).then(|| {
        let to = field.clone();
        Button::new("acct-code-paste", folio_i18n::tr!("cloud-acct-paste-code")).outline().sm().icon(IconName::ClipboardPaste).on_click(move |_, window, cx| {
            to.update(cx, |f, cx| f.take_all(window, cx));
            crate::text_menu::paste(window, cx);
        })
    }));
    if bad > 0 { shake(row, replay_id("acct-code-shake", bad), &t).into_any_element() } else { row.into_any_element() }
}

/// The end of a flow: a mark drawn in its tile, a title and a line under it.
pub fn done(title: impl Into<SharedString>, sub: Option<SharedString>, epoch: usize, cx: &App) -> AnyElement {
    let t = tokens(cx).clone();
    let ink = t.accent_text;
    let mark = div().size(px(26.)).with_animation(replay_id("acct-check", epoch), anim(&t, Duration::from_millis(420), t.ease_out), {
        let still = t.reduce_motion;
        move |d, v| if still { d.opacity(v).child(check(1., ink)) } else { d.child(check(v, ink)) }
    });
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(t.space_2)
        .pt(t.space_4)
        .pb(t.space_2)
        .child(div().size(px(48.)).flex().items_center().justify_center().rounded(t.radius_lg).bg(t.accent_soft).child(mark))
        .child(div().pt(t.space_1).font_family(t.title_family()).text_size(t.text_h2).text_color(t.text_strong).child(title.into()))
        .children(sub.map(|s| div().text_size(t.text_md).text_color(t.text_muted).text_center().child(s)))
        .into_any_element()
}

/// Lucide's check, drawn up to `v` of its length.
fn check(v: f32, ink: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b: Bounds<Pixels>, _, window, _| {
            let k = b.size.width / 24.;
            let at = |x: f32, y: f32| point(b.left() + k * x, b.top() + k * y);
            // From the left end: 5√2, then 11√2.
            let (short, total) = (5., 16.);
            let run = v.clamp(0., 1.) * total;
            if run <= 0.05 {
                return;
            }
            let mut p = PathBuilder::stroke(k * 2.4);
            p.move_to(at(4., 12.));
            let a = run.min(short);
            p.line_to(at(4. + a, 12. + a));
            if run > short {
                let c = run - short;
                p.line_to(at(9. + c, 17. - c));
            }
            if let Ok(path) = p.build() {
                window.paint_path(path, ink);
            }
        },
    )
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        for ok in ["a@b.es", " ana.ruiz+folio@correo.example.com ", "ñu@casa.org"] {
            assert!(is_email(ok), "{ok}");
        }
        for no in ["", "a", "a@b", "@b.es", "a@.es", "a@b.", "a@b.c", "a b@c.es", "a@b@c.es", "a@b..es"] {
            assert!(!is_email(no), "{no}");
        }
    }

    #[test]
    fn two_passwords_differ_once_the_second_is_whole() {
        assert!(!differ("abcd", "ab") && !differ("abcd", "") && !differ("abcd", "abcd"));
        assert!(differ("abcd", "abce") && differ("abcd", "abcde"));
    }

    #[test]
    fn this_computer_has_a_name() {
        let l = device_label();
        assert!(!l.is_empty() && l.chars().count() <= 60);
    }
}
