//! Changes made here to an event of an account that the server refused, because somebody changed it there first.

use folio_core::calendar::{ItemData, WriteOp};
use folio_i18n::tr;

/// A change the server refused (one row of `cal_conflicts`), as the notice shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Conflict {
    pub seq: i64,
    pub source_id: String,
    /// The calendar's name and, after it, the account's («Trabajo · iCloud»).
    pub where_: String,
    /// The service the other version is on («iCloud», the server's name).
    pub service: String,
    /// What the user had made (`None`: they had deleted it).
    pub mine: Option<ItemData>,
    /// What the server has now (`None`: it was deleted there).
    pub server: Option<ItemData>,
}

impl Conflict {
    pub fn title(&self) -> String {
        self.mine.as_ref().or(self.server.as_ref()).map(|d| d.title.clone()).unwrap_or_else(|| tr!("cal-conflict-event"))
    }

    /// What happened.
    pub fn said(&self) -> String {
        let (title, service) = (self.title(), self.service.as_str());
        match (&self.mine, &self.server) {
            (None, _) => tr!("cal-conflict-not-deleted", title = title.as_str(), service = service),
            (Some(_), None) => tr!("cal-conflict-not-saved-deleted", title = title.as_str(), service = service),
            _ => tr!("cal-conflict-not-saved-changed", title = title.as_str(), service = service),
        }
    }

    /// What doing it again is called.
    pub fn recover(&self) -> String {
        if self.mine.is_some() && self.server.is_none() { tr!("cal-conflict-recreate") } else { tr!("cal-conflict-recover") }
    }
}

/// The service an account is on, in words.
pub fn service_name(provider: &str, display: &str) -> String {
    match provider {
        "icloud" => "iCloud".into(),
        "microsoft" => "Outlook".into(),
        "google" => "Google Calendar".into(),
        _ => {
            // A CalDAV account is known by its server.
            let host = display.rsplit('@').next().unwrap_or(display);
            if host.is_empty() || host == display { tr!("cal-conflict-server") } else { host.to_string() }
        }
    }
}

/// «de iCloud», «del servidor».
pub fn of_service(service: &str) -> String {
    let generic = folio_i18n::Lang::ALL.iter().any(|l| folio_i18n::tr_in(*l, "cal-conflict-server", None) == service);
    if generic { tr!("cal-conflict-of-server") } else { tr!("cal-conflict-of", service = service) }
}

/// The conflicts of the notebook, oldest first (read on the background executor).
pub fn load(store: &folio_store::Store) -> anyhow::Result<Vec<Conflict>> {
    let mut out = Vec::new();
    let sources = store.cal_sources()?;
    let accounts = store.cal_accounts()?;
    for e in store.cal_conflicts(None)? {
        let src = sources.iter().find(|s| s.id == e.source_id);
        let link = store.cal_source_link(&e.source_id)?;
        let acct = link.as_ref().and_then(|l| accounts.iter().find(|a| a.account.id == l.account_id));
        let service = acct.map(|a| service_name(&a.account.provider, &a.account.display)).unwrap_or_else(|| tr!("cal-conflict-server"));
        let where_ = match (src, acct) {
            (Some(s), Some(a)) => format!("{} · {}", s.name, a.account.display),
            (Some(s), None) => s.name.clone(),
            _ => String::new(),
        };
        let server = store.cal_source_item(&e.source_id, &e.external_id)?.map(|(it, _)| it.data);
        let mine = match &e.op {
            WriteOp::Create { data, .. } | WriteOp::Update { data, .. } => Some(data.clone()),
            WriteOp::Delete { .. } => None,
        };
        out.push(Conflict { seq: e.seq, source_id: e.source_id, where_, service, mine, server });
    }
    Ok(out)
}

/// One side of the comparison: what is different is what the user needs to see.
pub fn version_text(d: Option<&ItemData>, other: Option<&ItemData>, when_text: &dyn Fn(&ItemData) -> String) -> String {
    match (d, other) {
        (None, _) => tr!("cal-conflict-deleted"),
        (Some(d), Some(o)) if d.title != o.title => tr!("cal-conflict-title-when", title = d.title.as_str(), when = when_text(d)),
        (Some(d), _) => {
            let mut s = when_text(d);
            if !d.location.is_empty() {
                s.push_str(&format!(" · {}", d.location));
            }
            s
        }
    }
}
