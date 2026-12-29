//! `folio://open/<page>?n=<notebook>#<block>` from outside Folio: a link pressed in a web page, a mail or another
//! program. It comes in like a backup file does (the command line, a second launch, the system's open event).
//!
//! Anyone can write such a link, so it only ever navigates: no action, setting, file or import can be asked for,
//! nothing else in it is read, and the page has to exist in the notebook. The notebook is only its id (`n`), added
//! by «Copiar enlace», and one that is locked asks for its password as always.

use std::sync::Mutex;

use gpui::Context;

use crate::app::{Dest, FolioApp};

/// Longer than any address Folio writes.
const MAX: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub page: String,
    pub notebook: Option<String>,
    pub block: Option<String>,
}

static PENDING: Mutex<Option<Target>> = Mutex::new(None);
/// The notebook that is open, for the links that are copied.
static HERE: Mutex<Option<String>> = Mutex::new(None);

/// Is this argument an address of ours (well written or not)?
pub fn is_link(s: &str) -> bool {
    s.trim_start().get(..6).is_some_and(|p| p.eq_ignore_ascii_case("folio:"))
}

/// Ids are UUIDs, and those of older notebooks are plain words and numbers.
fn id_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 128 && s.chars().all(|c| c.is_alphanumeric() || "-_.:".contains(c)) && !s.contains("..")
}

pub fn parse(link: &str) -> Option<Target> {
    let l = link.trim();
    if l.len() > MAX || l.chars().any(|c| c.is_control()) {
        return None;
    }
    let (page, block) = crate::mention::target_of(l)?;
    let query = l.split('#').next().and_then(|l| l.split_once('?')).map_or("", |(_, q)| q);
    let notebook = query.split('&').find_map(|p| p.strip_prefix("n=")).and_then(crate::mention::decode_component).filter(|n| id_ok(n));
    (id_ok(&page) && block.as_deref().is_none_or(id_ok)).then_some(Target { page, notebook, block })
}

/// Go there as soon as it can be done. The last one wins.
pub fn queue(link: &str) {
    match parse(link) {
        Some(t) => {
            crate::diag::info("links: a page was asked for from outside", &[("block", t.block.is_some().into()), ("notebook", t.notebook.is_some().into())]);
            *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(t);
        }
        None => crate::diag::warn("links: an address from outside is not valid, ignored", &[("length", link.len().into())]),
    }
}

/// A page of any notebook of this computer: what Folio itself cites.
pub fn go(page: &str, notebook: Option<String>, block: Option<String>) {
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(Target { page: page.into(), notebook, block });
}

pub fn set_notebook(id: Option<String>) {
    *HERE.lock().unwrap_or_else(|e| e.into_inner()) = id;
}

/// The address for outside Folio of a page of the open notebook, or of one of its blocks.
pub fn outside(page: &str, block: Option<&str>) -> String {
    let uri = match block {
        Some(b) => crate::mention::block_uri(page, b),
        None => crate::mention::page_uri(page),
    };
    let here = HERE.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let Some(n) = here else { return uri };
    let n = format!("?n={}", crate::mention::encode_component(&n));
    match uri.split_once('#') {
        Some((p, b)) => format!("{p}{n}#{b}"),
        None => uri + &n,
    }
}

/// The address as it is kept inside the notebook: without the notebook.
pub fn inside(uri: &str) -> String {
    match uri.split_once('?') {
        Some((p, rest)) => match rest.split_once('#') {
            Some((_, b)) => format!("{p}#{b}"),
            None => p.to_string(),
        },
        None => uri.to_string(),
    }
}

impl FolioApp {
    /// From `tick`: go where a link from outside points, once the notebook is open and unlocked.
    pub(crate) fn deep_link_tick(&mut self, cx: &mut Context<Self>) {
        if !self.bk.settled || self.is_locked() {
            return;
        }
        let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
        let (Some(t), Some(here)) = (pending.clone(), self.notebook_id.clone()) else { return };
        // Another notebook of this computer: it is opened first (one that is not here, or was deleted, is not looked for).
        if let Some(n) = t.notebook.clone().filter(|n| *n != here)
            && self.data_dir_for_menu().is_some_and(|d| folio_store::notebooks::list(&d).iter().any(|i| i.id == n))
        {
            // (it is asked for once: if it does not open, the page is looked for in the one that is)
            if let Some(p) = pending.as_mut() {
                p.notebook = None;
            }
            drop(pending);
            self.switch_notebook(&n, cx);
            return;
        }
        if self.rows.is_empty() && self.reader.is_none() {
            return;
        }
        *pending = None;
        drop(pending);
        if self.rows.iter().any(|r| r.id == t.page) {
            // (the CI smoke tests look for this line)
            eprintln!("[folio] opened a page from a link");
            self.go_to(&t.page, Dest::Current, t.block, false, cx);
        // (no page: only its notebook was asked for)
        } else if !t.page.is_empty() {
            self.toast_info(folio_i18n::tr_static!("shell-misc-link-missing"), cx);
        }
    }

    /// «Copiar enlace» of a page.
    pub(crate) fn copy_page_link(&mut self, id: &str, cx: &mut Context<Self>) {
        crate::selection::port(cx).write(gpui::ClipboardItem::new_string(outside(id, None)), cx);
        self.toast_info(folio_i18n::tr_static!("editor-blocks-menu-link-copied"), cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_only_names_a_page() {
        let t = |p: &str, n: Option<&str>, b: Option<&str>| Some(Target { page: p.into(), notebook: n.map(Into::into), block: b.map(Into::into) });
        assert_eq!(parse("folio://open/abc-1"), t("abc-1", None, None));
        assert_eq!(parse(" FOLIO://open/abc?n=lib-2#b3 "), t("abc", Some("lib-2"), Some("b3")));
        assert_eq!(parse("folio://open/abc?x=1&n=../../etc"), t("abc", None, None), "a path is not a notebook");
        for bad in [
            "folio://open/",
            "folio://open/a/b",
            "folio://open/..%2F..%2Fetc",
            "folio://open/a%00b",
            "folio://open/a b",
            "folio://import/a",
            "folio://settings",
            "folio:open",
            "https://open/abc",
            "file:///etc/passwd",
            "folio://open/a#<script>",
            "--data-dir",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
        assert_eq!(parse(&format!("folio://open/{}", "a".repeat(600))), None);
        assert!(is_link("folio://x") && is_link("FOLIO:") && !is_link("folios.foliobackup") && !is_link("ñ"));
    }

    #[test]
    fn links_copied_outside_come_back_plain() {
        set_notebook(Some("mi libreta".into()));
        assert_eq!(outside("p1", None), "folio://open/p1?n=mi%20libreta");
        assert_eq!(outside("p1", Some("b2")), "folio://open/p1?n=mi%20libreta#b2");
        set_notebook(None);
        assert_eq!(outside("p1", None), "folio://open/p1");
        assert_eq!(inside("folio://open/p1?n=x#b2"), "folio://open/p1#b2");
        assert_eq!(inside("folio://open/p1?n=x"), "folio://open/p1");
        assert_eq!(inside("folio://open/p1#b2"), "folio://open/p1#b2");
    }
}
