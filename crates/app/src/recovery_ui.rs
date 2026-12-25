//! The recovery-key box shared by the create flow and the dialogs: the key in numbered groups,
//! "Guardar PDF" and "Copiar", plus what those two buttons do. Where the key goes: the screen, the
//! PDF the user chooses, and (on request) the clipboard, which is emptied after 60 seconds if it
//! still holds the key. Nowhere else.

use std::path::PathBuf;

use folio_ui::forms::KeyGrid;
use folio_ui::prelude::*;
use gpui::prelude::*;
use gpui::{App, ClickEvent, ClipboardItem, Context, IntoElement, SharedString, Window, div};
use zeroize::Zeroizing;

use folio_i18n::tr;

use crate::keys;
use crate::recovery_pdf::{self, SheetInfo};

/// The box with the key and its two actions. `copied`: show "Copiada" feedback.
pub fn key_panel(
    id: &str,
    key_text: &str,
    epoch: usize,
    copied: bool,
    on_pdf: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_copy: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    t: &folio_ui::Tokens,
) -> impl IntoElement {
    let groups: Vec<SharedString> = recovery_pdf::key_groups(key_text).into_iter().map(Into::into).collect();
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(t.space_3)
        .p(t.space_4)
        .rounded(t.radius_lg)
        .bg(t.surface)
        .border_1()
        .border_color(t.border)
        .child(
            div()
                .flex()
                .items_center()
                .gap(t.space_2)
                .text_size(t.text_caption)
                .text_color(t.text_faint)
                .child(Icon::new(IconName::KeyRound).size(t.icon_sm).color(t.text_faint))
                .child(tr!("data-security-key-panel-title")),
        )
        .child(KeyGrid::new(SharedString::from(format!("{id}-grid")), groups).epoch(epoch))
        .child(
            div()
                .flex()
                .items_center()
                .gap(t.space_2)
                .child(Button::new(SharedString::from(format!("{id}-pdf")), tr!("data-security-key-save-pdf")).outline().icon(IconName::Download).on_click(on_pdf))
                .child(
                    Button::new(SharedString::from(format!("{id}-copy")), if copied { tr!("data-security-key-copied") } else { tr!("data-security-key-copy") })
                        .outline()
                        .icon(if copied { IconName::Check } else { IconName::Copy })
                        .on_click(on_copy),
                )
                .children(copied.then(|| {
                    div().flex_1().min_w_0().text_size(t.text_xs).text_color(t.text_faint).child(tr!("data-security-key-clipboard-note"))
                })),
        )
}

/// Put the key on the clipboard and empty the clipboard after [`keys::CLIPBOARD_CLEAR_AFTER`] if it
/// still holds the key (something else copied meanwhile is left alone). Debug builds skip the
/// clipboard entirely when `FOLIO_TEST_NO_CLIPBOARD` is set (automated runs).
pub fn copy_key(cx: &mut App, key: &Zeroizing<String>) {
    if cfg!(debug_assertions) && std::env::var_os("FOLIO_TEST_NO_CLIPBOARD").is_some() {
        return;
    }
    cx.write_to_clipboard(ClipboardItem::new_string(key.to_string()));
    let key = key.clone();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(keys::CLIPBOARD_CLEAR_AFTER).await;
        cx.update(|cx| {
            let now = crate::picker::clipboard(cx).and_then(|c| c.text());
            if keys::clipboard_holds_key(now.as_deref(), &key) {
                cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
            }
        })
        ;
    })
    .detach();
}

fn default_dir() -> PathBuf {
    std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("Documents")).filter(|p| folio_store::fs::is_dir(&p)).unwrap_or_else(|| PathBuf::from("."))
}

/// "Guardar PDF": ask where (native save dialog), write the sheet there, report back with
/// `done(view, Ok(Some(path)) | Ok(None) /* cancelled */ | Err(message))`. Debug builds write to
/// `FOLIO_RECOVERY_PDF_PATH` instead of asking (automated runs).
pub fn save_pdf<V: 'static>(
    cx: &mut Context<V>,
    notebook: String,
    created_ms: i64,
    key: Zeroizing<String>,
    done: impl FnOnce(&mut V, Result<Option<PathBuf>, String>, &mut Context<V>) + 'static,
) {
    save_sheet(cx, false, notebook, created_ms, key, done);
}

/// [`save_pdf`] for the recovery key of a Folio Cloud account.
pub fn save_account_pdf<V: 'static>(
    cx: &mut Context<V>,
    email: String,
    key: Zeroizing<String>,
    done: impl FnOnce(&mut V, Result<Option<PathBuf>, String>, &mut Context<V>) + 'static,
) {
    save_sheet(cx, true, email, keys::now_ms(), key, done);
}

fn save_sheet<V: 'static>(
    cx: &mut Context<V>,
    account: bool,
    notebook: String,
    created_ms: i64,
    key: Zeroizing<String>,
    done: impl FnOnce(&mut V, Result<Option<PathBuf>, String>, &mut Context<V>) + 'static,
) {
    let forced = if cfg!(debug_assertions) { std::env::var_os("FOLIO_RECOVERY_PDF_PATH").map(PathBuf::from) } else { None };
    let ask = if forced.is_none() { Some(crate::picker::new_path(cx, &default_dir(), Some(&if account { recovery_pdf::suggested_file_name(&tr!("cloud-acct-pdf-file")) } else { recovery_pdf::suggested_file_name(&notebook) }))) } else { None };
    cx.spawn(async move |this, cx| {
        let path = match (forced, ask) {
            (Some(p), _) => Some(p),
            (None, Some(rx)) => match rx.await {
                Ok(Ok(p)) => p,
                Ok(Err(e)) => {
                    crate::diag::warn("keyring: could not open the save dialog for the recovery sheet", &[("error", crate::diag::err(&e))]);
                    this.update(cx, |v, cx| done(v, Err(tr!("data-security-key-save-dialog-failed", error = e.to_string().as_str())), cx)).ok();
                    return;
                }
                Err(_) => None,
            },
            (None, None) => None,
        };
        let Some(path) = path else {
            this.update(cx, |v, cx| done(v, Ok(None), cx)).ok();
            return;
        };
        let target = path.clone();
        let res = cx
            .background_spawn(async move {
                let info = SheetInfo { notebook_name: &notebook, created_ms, account };
                recovery_pdf::save(&target, &info, &key)
            })
            .await;
        this.update(cx, |v, cx| done(v, res.map(|_| Some(path)), cx)).ok();
    })
    .detach();
}
