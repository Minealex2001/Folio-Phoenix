//! Read tools added after the first registry (owned by the «more tools» work; see docs/QUILL_ARQUITECTURA.md,
//! «Herramientas»): `listar_papelera`, `enlaces_pagina`, `historial_pagina` and `listar_calendarios`.
//! [`crate::read_tools::run_read`] sends here every read tool it does not know itself.
//!
//! Like the other reads they never ask and never change anything, and the notebook text they return (titles,
//! labels) goes inside `<datos>`. Titles and ids of pages may be shown to anyone; what a page holds (its links,
//! the labels of its versions) only when [`ReadCtx`] lets the caller read that page.

use std::collections::HashSet;

use folio_store::{SnapshotReason, Store, TargetState};
use serde_json::{Map, Value, json};

use crate::agent::ToolOutcome;
use crate::chunk::day_es;
use crate::prompt::data_block;
use crate::read_tools::{ReadCtx, arg, arg_n, resolve_page, result};
use crate::tools;

const DAY_MS: i64 = 86_400_000;

/// Links listed per direction in one `enlaces_pagina` call.
pub const MAX_LINKS: usize = 200;

/// This module runs the read tool `name`.
pub fn handles(name: &str) -> bool {
    matches!(name, tools::T_LISTAR_PAPELERA | tools::T_ENLACES_PAGINA | tools::T_HISTORIAL_PAGINA | tools::T_LISTAR_CALENDARIOS)
}

/// Run one of the tools [`handles`] says yes to.
pub fn run(store: &Store, name: &str, m: &Map<String, Value>, ctx: &ReadCtx) -> Result<ToolOutcome, String> {
    match name {
        tools::T_LISTAR_PAPELERA => listar_papelera(store, ctx),
        tools::T_ENLACES_PAGINA => enlaces_pagina(store, m, ctx),
        tools::T_HISTORIAL_PAGINA => historial_pagina(store, m, ctx),
        tools::T_LISTAR_CALENDARIOS => listar_calendarios(store),
        _ => Err(folio_i18n::tr!("quillcore-errors-tool-unknown", name = name)),
    }
}

/// The pages such a call reads by name (an MCP host asks before reading one outside its list).
pub fn pages_targeted(store: &Store, name: &str, m: &Map<String, Value>) -> Vec<String> {
    match name {
        tools::T_ENLACES_PAGINA | tools::T_HISTORIAL_PAGINA => {
            let p = arg(m, "pagina");
            if p.is_empty() { Vec::new() } else { resolve_page(store, p, false).map(|p| vec![p.id]).unwrap_or_default() }
        }
        _ => Vec::new(),
    }
}

fn failed<E: std::fmt::Debug>(op: &'static str, what: impl FnOnce() -> String) -> impl FnOnce(E) -> String {
    move |e| {
        folio_log::warn("quill: reads: notebook error", &[("op", op.into()), ("error", folio_log::text(format!("{e:?}")))]);
        what()
    }
}

/// «miércoles, 16 de diciembre de 2026 a las 10:05» of a UTC instant, in the user's zone.
pub(crate) fn when_es(ms: i64, ctx: &ReadCtx) -> String {
    let local = ms + (ctx.offset_at)(ms);
    let day = local.div_euclid(DAY_MS);
    let min = local.rem_euclid(DAY_MS) / 60_000;
    format!("{} a las {:02}:{:02}", day_es(day), min / 60, min % 60)
}

fn icon(e: &Option<String>) -> String {
    e.as_deref().map(str::trim).filter(|e| !e.is_empty()).map(|e| format!("{e} ")).unwrap_or_default()
}

fn title_or(t: &str) -> &str {
    if t.trim().is_empty() { folio_i18n::tr_static!("common-untitled") } else { t }
}

fn listar_papelera(store: &Store, ctx: &ReadCtx) -> Result<ToolOutcome, String> {
    let trashed = store.list_trashed_pages().map_err(failed("read_trash", || folio_i18n::tr!("quillcore-errors-read-trash-failed")))?;
    let mut lines = Vec::new();
    for p in &trashed {
        let mut line = format!("- {}{} (id: {})", icon(&p.emoji), title_or(&p.title), p.id);
        if let Some(ms) = p.trashed_at_ms {
            line.push_str(&format!(" · a la papelera el {}", when_es(ms, ctx)));
        }
        if p.child_count > 0 {
            line.push_str(&format!(" · con {} {}", p.child_count, if p.child_count == 1 { "subpágina" } else { "subpáginas" }));
        }
        match &p.parent_title {
            Some(t) => line.push_str(&format!(" · volvería dentro de «{}»", title_or(t))),
            None if p.parent_id.is_some() => line.push_str(" · volvería a la raíz (su página madre ya no está)"),
            None => {}
        }
        lines.push(line);
    }
    let text = if lines.is_empty() { "(la papelera está vacía)".to_string() } else { lines.join("\n") };
    let body = data_block(tools::T_LISTAR_PAPELERA, &text);
    Ok(result(json!({"herramienta": tools::T_LISTAR_PAPELERA, "paginas": trashed.len()}), body, Vec::new()))
}

fn enlaces_pagina(store: &Store, m: &Map<String, Value>, ctx: &ReadCtx) -> Result<ToolOutcome, String> {
    let page = resolve_page(store, arg(m, "pagina"), false)?;
    if !ctx.readable(Some(&page.id)) {
        return Err(folio_i18n::tr!("quillcore-errors-no-permission-page").into());
    }
    let back = store.backlinks(&page.id, MAX_LINKS).map_err(failed("read_links", || folio_i18n::tr!("quillcore-errors-read-links-failed")))?;
    let out = store.outgoing(&page.id).map_err(failed("read_links", || folio_i18n::tr!("quillcore-errors-read-links-failed")))?;
    let mut lines = vec![format!("Páginas que enlazan a «{}»:", title_or(&page.title))];
    if back.is_empty() {
        lines.push("(ninguna)".into());
    }
    for g in &back {
        let n = g.links.len();
        let times = if n == 1 { String::new() } else { format!(" · {n} enlaces") };
        let trash = if g.trashed { " · en la papelera" } else { "" };
        lines.push(format!("- {}{} (id: {}){times}{trash}", icon(&g.emoji), title_or(&g.title), g.page_id));
    }
    lines.push(format!("Páginas a las que enlaza «{}»:", title_or(&page.title)));
    let mut seen = HashSet::new();
    let mut targets = 0usize;
    for l in &out {
        if !seen.insert(l.target.clone()) {
            continue;
        }
        targets += 1;
        let line = match (l.state, &l.title) {
            (TargetState::Missing, _) | (_, None) => format!("- (una página que ya no existe, id: {})", l.target),
            (TargetState::Trashed, Some(t)) => format!("- {}{} (id: {}) · en la papelera", icon(&l.emoji), title_or(t), l.target),
            (TargetState::Live, Some(t)) => format!("- {}{} (id: {})", icon(&l.emoji), title_or(t), l.target),
        };
        lines.push(line);
    }
    if targets == 0 {
        lines.push("(ninguna)".into());
    }
    let meta = json!({"herramienta": tools::T_ENLACES_PAGINA, "pagina": page.id, "enlazan_aqui": back.len(), "enlaza_a": targets});
    Ok(result(meta, data_block(tools::T_ENLACES_PAGINA, &lines.join("\n")), Vec::new()))
}

fn reason_es(r: SnapshotReason) -> &'static str {
    match r {
        SnapshotReason::Manual => "guardada a mano",
        SnapshotReason::Auto => "automática",
        SnapshotReason::BeforeRestore => "antes de restaurar otra versión",
        SnapshotReason::Quill => "antes de un cambio de Quill o de otra app",
    }
}

fn historial_pagina(store: &Store, m: &Map<String, Value>, ctx: &ReadCtx) -> Result<ToolOutcome, String> {
    let page = resolve_page(store, arg(m, "pagina"), false)?;
    if !ctx.readable(Some(&page.id)) {
        return Err(folio_i18n::tr!("quillcore-errors-no-permission-page").into());
    }
    let limit = arg_n(m, "limite", 20, 50);
    let mut snaps = store.list_snapshots(&page.id).map_err(failed("read_history", || folio_i18n::tr!("quillcore-errors-read-history-failed")))?;
    snaps.sort_by(|a, b| b.created_at_ms.cmp(&a.created_at_ms).then(b.id.cmp(&a.id)));
    let total = snaps.len();
    let mut lines = Vec::new();
    for s in snaps.iter().take(limit) {
        let mut line = format!("- versión {} · {} · {} · {} {}", s.id, when_es(s.created_at_ms, ctx), reason_es(s.reason), s.n_blocks, if s.n_blocks == 1 { "bloque" } else { "bloques" });
        if let Some(l) = s.label.as_deref().map(str::trim).filter(|l| !l.is_empty() && *l != "before restore") {
            line.push_str(&format!(" · «{l}»"));
        }
        if s.title != page.title {
            line.push_str(&format!(" · entonces se llamaba «{}»", title_or(&s.title)));
        }
        if s.pinned {
            line.push_str(" · fijada");
        }
        lines.push(line);
    }
    let text = if lines.is_empty() { "(esta página no tiene versiones guardadas)".to_string() } else { lines.join("\n") };
    let body = data_block(tools::T_HISTORIAL_PAGINA, &text);
    Ok(result(json!({"herramienta": tools::T_HISTORIAL_PAGINA, "pagina": page.id, "versiones": total, "mostradas": lines.len()}), body, Vec::new()))
}

/// The provider of a calendar source in Spanish.
fn provider_es(p: &str) -> &str {
    match p {
        "ics" => "suscripción",
        "caldav" => "cuenta CalDAV",
        "icloud" => "cuenta de iCloud",
        "microsoft" => "cuenta de Microsoft",
        "google" => "cuenta de Google",
        "system" => "calendario del sistema",
        other => other,
    }
}

fn listar_calendarios(store: &Store) -> Result<ToolOutcome, String> {
    let cals = store.cal_calendars().map_err(failed("read_calendars", || folio_i18n::tr!("quillcore-errors-read-calendar-failed")))?;
    let sources = store.cal_sources().map_err(failed("read_calendars", || folio_i18n::tr!("quillcore-errors-read-calendar-failed")))?;
    let mut lines = vec!["Calendarios propios de la libreta (Quill puede crear, cambiar y borrar sus eventos):".to_string()];
    if cals.is_empty() {
        lines.push("(ninguno: el usuario puede crear uno en el Calendario)".into());
    }
    for c in &cals {
        lines.push(format!("- {} (id: {}){}", title_or(&c.name), c.id, if c.visible { "" } else { " · oculto" }));
    }
    if !sources.is_empty() {
        lines.push("Calendarios de cuentas y suscripciones (Quill solo los lee; los cambios se hacen en el Calendario):".into());
        for s in &sources {
            lines.push(format!("- {} (id: {}) · {}{}", title_or(&s.name), s.id, provider_es(&s.provider), if s.visible { "" } else { " · oculto" }));
        }
    }
    let meta = json!({"herramienta": tools::T_LISTAR_CALENDARIOS, "propios": cals.len(), "de_cuentas": sources.len()});
    Ok(result(meta, data_block(tools::T_LISTAR_CALENDARIOS, &lines.join("\n")), Vec::new()))
}
