//! The person's connections: one for each key, also several of one provider (the desktop's Ajustes › Quill ›
//! Conexiones), and how much of its model's context each one uses.

use folio_i18n::tr;

use super::*;

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillConn {
    pub id: String,
    pub provider: String,
    /// What it was called, or its provider.
    pub name: String,
    /// «Mistral AI (UE)».
    pub place: String,
    pub model: String,
    /// It answers now.
    pub now: bool,
    /// Its key is in the phone.
    pub ready: bool,
    pub regions: Vec<QuillRegion>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillLevel {
    pub name: String,
    pub fits: String,
    /// «32K».
    pub size: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillLevels {
    pub levels: Vec<QuillLevel>,
    /// Which one, from 0.
    pub at: u32,
    /// What the provider says that the model takes.
    pub about: String,
    /// What each question may cost with it.
    pub cost: String,
}

/// What a connection is called where there may be others.
pub(super) fn called(p: &Prefs, id: &str) -> String {
    let c = &p.conns[id];
    let name = c["name"].as_str().unwrap_or_default().trim();
    if !name.is_empty() {
        return name.into();
    }
    let kind = c["provider"].as_str().and_then(known).unwrap_or(ProviderKind::Embedded);
    let same = p.conns.iter().filter(|(_, x)| x["provider"] == c["provider"] && x["name"].as_str().unwrap_or_default().trim().is_empty()).position(|(x, _)| x == id).unwrap_or(0);
    if same == 0 { kind.label().into() } else { format!("{} {}", kind.label(), same + 1) }
}

/// Seen from one of them.
fn from(p: &Prefs, id: &str) -> Option<(Prefs, ProviderKind)> {
    let mut p = p.clone();
    let kind = p.pick(id)?;
    Some((p, kind))
}

#[uniffi::export]
impl Folio {
    pub fn quill_conns(&self) -> Vec<QuillConn> {
        let me = &self.0;
        let p = Prefs::read(me);
        p.conns
            .keys()
            .filter_map(|id| {
                let (q, kind) = from(&p, id)?;
                let now = q.region(kind);
                let mut regions: Vec<Region> = kind.regions().to_vec();
                regions.sort_by_key(|r| Some(*r) != now);
                Some(QuillConn {
                    id: id.clone(),
                    provider: kind.id().into(),
                    name: called(&p, id),
                    place: place_of(kind, now),
                    model: q.model(kind),
                    now: p.provider == Some(kind) && p.conn(kind) == Some(id),
                    ready: key_in(me, &q, kind).is_some(),
                    regions: regions.into_iter().map(|r| QuillRegion { id: r.id().into(), name: r.label().into() }).collect(),
                })
            })
            .collect()
    }

    /// One more, and answer with it from now on. The key goes to the phone's Keystore and nowhere else.
    pub fn quill_connect(&self, provider: String, name: String, region: Option<String>, model: String, key: String) -> Result<()> {
        let me = &self.0;
        let Some(kind) = known(&provider) else { return Err(Problem::again()) };
        let id = folio_cloud_proto::Uuid::new_v4().to_string();
        let key = Zeroizing::new(key.trim().to_string());
        me.place.secrets.put(&conn_key(&id), key.as_bytes()).map_err(|_| Problem::Other { text: tr!("mobile-quill-key-not-kept") })?;
        let region = region.filter(|r| Region::from_id(r).is_some()).or(kind.default_region().map(|r| r.id().to_string()));
        keep(me, |p| {
            let models: Vec<&String> = [&model].into_iter().filter(|m| !m.is_empty()).collect();
            p.conns.insert(id.clone(), json!({ "id": id, "provider": kind.id(), "name": name.trim(), "region": region, "url": "", "models": models }));
        })?;
        self.quill_use(id, region, model, None)
    }

    pub fn quill_conn_rename(&self, id: String, name: String) -> Result<()> {
        keep(&self.0, |p| {
            if let Some(c) = p.conns.get_mut(&id) {
                c["name"] = json!(name.trim());
            }
        })?;
        self.0.settings_sync();
        Ok(())
    }

    /// How much of its context the model of a connection (or Quill Cloud) uses. The provider is asked how much it takes.
    pub fn quill_levels(&self, conn: String) -> Option<QuillLevels> {
        let me = &self.0;
        let (p, kind) = from(&Prefs::read(me), &conn)?;
        let (max, model) = if kind == ProviderKind::Cloud {
            let m = cloud_model(&p);
            (cloud::context_of(&m), cloud::name_of(&m))
        } else {
            let c = p.config(me, kind, 8);
            if c.model.is_empty() || !kind.is_cloud() {
                return None;
            }
            (levels::ask(c.clone()), c.model)
        };
        let sizes = levels::tokens(max.unwrap_or(levels::UNKNOWN_MAX));
        let at = levels::index(p.level(kind));
        let size = |t: u32| levels::label(t);
        Some(QuillLevels {
            levels: levels::texts().into_iter().zip(sizes).map(|((name, fits), t)| QuillLevel { name: name.into(), fits: fits.into(), size: size(t) }).collect(),
            at: at as u32,
            about: match max {
                Some(m) => tr!("quillui-ctx-cloud-max", model = model.as_str(), max = size(m).as_str(), provider = kind.label()),
                None => tr!("quillui-ctx-cloud-unknown", provider = kind.label(), unknown = size(levels::UNKNOWN_MAX).as_str()),
            },
            cost: tr!("quillui-ctx-cost", tokens = size(sizes[at]).as_str()),
        })
    }

    pub fn set_quill_level(&self, conn: String, at: u32) -> Result<()> {
        let Some(l) = levels::IDS.get(at as usize) else { return Ok(()) };
        keep(&self.0, |p| {
            let id = if p.conns.contains_key(&conn) { conn } else { CLOUD_ID.into() };
            p.levels.insert(id, *l);
        })?;
        self.0.settings_sync();
        Ok(())
    }
}
