//! Which model each thing uses, and what has been spent: Ajustes › Quill, as on a computer.

use folio_i18n::tr;
use folio_quill::tasks::Task;
use folio_quill::usage::{self, provider_short};

use super::*;

/// What the phone does with a model (the rest is done on a computer, and what is chosen for it is kept).
const HERE: [Task; 3] = [Task::Chat, Task::Editor, Task::MeetingSummary];

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum TaskPick {
    /// What the chat uses.
    Same,
    /// It does nothing.
    Off,
    Use { provider: String, model: String },
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillTask {
    pub id: String,
    pub name: String,
    pub about: String,
    pub pick: TaskPick,
    /// «Mistral · mistral-large»; `None`: nothing.
    pub now: Option<String>,
}

/// One of the models there are to choose from.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillOption {
    pub provider: String,
    pub model: String,
    pub name: String,
    pub place: String,
}

/// What one provider has been asked, counted on this phone.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuillUsage {
    pub id: String,
    pub name: String,
    /// In the phone: free.
    pub local: bool,
    pub today: u64,
    pub month: u64,
    /// «Gasto estimado este mes: ≈ 0,45 US$».
    pub cost: Option<String>,
    /// How it was estimated, or why it was not.
    pub note: Option<String>,
    /// A warning once a month, after this many.
    pub limit: Option<u64>,
    /// The provider's own page.
    pub site: Option<String>,
}

/// The day it is here.
fn today() -> i64 {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    (ms + crate::calendar::offset_at(ms)).div_euclid(86_400_000)
}

pub(crate) fn begin(data: &std::path::Path) {
    usage::init(data, today);
}

/// What its uses are counted by: its connection, or itself.
pub(super) fn count_id(p: &Prefs, kind: ProviderKind) -> String {
    p.conn(kind).cloned().unwrap_or_else(|| kind.id().into())
}

fn target(p: &Prefs, v: &Value) -> Option<(ProviderKind, String)> {
    let (c, model) = (v["connection"].as_str()?, v["model"].as_str()?.to_string());
    let kind = if c == CLOUD_ID { ProviderKind::Cloud } else { p.conns.get(c).and_then(|c| known(c["provider"].as_str()?)).or_else(|| known(c).filter(|k| !k.needs_key()))? };
    Some((kind, model))
}

impl Prefs {
    /// What is chosen, seen from one of the things Quill does.
    pub(super) fn of(mut self, t: Task) -> Self {
        match self.tasks.get(t.id()).cloned() {
            Some(v) if v == "off" && t != Task::Chat => (self.provider, self.off) = (None, true),
            Some(v) if t != Task::Chat => {
                // (one that is not here: that of the chat, as on a computer)
                if let Some((kind, model)) = target(&self, &v) {
                    if let Some(c) = v["connection"].as_str().filter(|c| self.conns.contains_key(*c)) {
                        self.picks.insert(kind.id().into(), c.into());
                    }
                    self.provider = Some(kind);
                    self.models.insert(kind.id().into(), model);
                }
            }
            _ => {}
        }
        self
    }

    /// Nothing answers: it was switched off, or nothing is chosen.
    pub(super) fn nobody(&self) -> String {
        if self.off { tr!("quillset-meet-task-off") } else { tr!("quillset-service-no-provider") }
    }
}

pub(super) fn task(id: &str) -> Task {
    Task::from_id(id).unwrap_or(Task::Chat)
}

fn named(kind: ProviderKind, model: &str) -> String {
    let model = if kind == ProviderKind::Cloud { cloud::name_of(model) } else { model.to_string() };
    if model.is_empty() { short_label(kind).to_string() } else { format!("{} · {model}", short_label(kind)) }
}

#[uniffi::export]
impl Folio {
    /// What answers for one of the things Quill does (`quill_now`: the chat).
    pub fn quill_now_for(&self, task: String) -> Option<QuillNow> {
        now_of(&Prefs::read(&self.0).of(self::task(&task)))
    }

    pub fn quill_tasks(&self) -> Vec<QuillTask> {
        let p = Prefs::read(&self.0);
        HERE.into_iter()
            .map(|t| {
                let pick = match p.tasks.get(t.id()).filter(|_| t != Task::Chat) {
                    Some(v) if v == "off" => TaskPick::Off,
                    Some(v) => target(&p, v).map_or(TaskPick::Same, |(k, m)| TaskPick::Use { provider: k.id().into(), model: m }),
                    None => TaskPick::Same,
                };
                let q = p.clone().of(t);
                let now = q.provider.map(|k| named(k, &if k == ProviderKind::Cloud { cloud_model(&q) } else if k == ProviderKind::Nano { String::new() } else { q.model(k) }));
                QuillTask { id: t.id().into(), name: t.label().into(), about: t.description().into(), pick, now }
            })
            .collect()
    }

    /// The models that can be chosen: those of the keys kept here, Quill Cloud's and the phone's own.
    pub fn quill_options(&self) -> Vec<QuillOption> {
        let me = &self.0;
        let p = Prefs::read(me);
        let mut out = Vec::new();
        let mut add = |k: ProviderKind, model: String, place: String| out.push(QuillOption { provider: k.id().into(), name: named(k, &model), model, place });
        if let Some(i) = cloud::now() {
            for m in cloud::choices(&i, !p.cloud_far) {
                add(ProviderKind::Cloud, m.id.clone(), cloud::model_about(m).into());
            }
        }
        if lock(&me.nano).is_some() {
            add(ProviderKind::Nano, String::new(), tr!("quillset-usageset-nothing-leaves"));
        }
        for k in providers::cloud_kinds().into_iter().filter(|k| key_of(me, *k).is_some()) {
            let mut models: Vec<String> = p.conn(k).and_then(|id| p.conns.get(id)?["models"].as_array()).into_iter().flatten().filter_map(|m| m.as_str().map(str::to_string)).collect();
            let now = p.model(k);
            if !now.is_empty() && !models.contains(&now) {
                models.insert(0, now);
            }
            for m in models {
                add(k, m, place_of(k, p.region(k)));
            }
        }
        if p.provider == Some(ProviderKind::Fake) {
            add(ProviderKind::Fake, p.model(ProviderKind::Fake), String::new());
        }
        out
    }

    pub fn set_quill_task(&self, task: String, pick: TaskPick) -> Result<()> {
        let Some(t) = Task::from_id(&task).filter(|t| *t != Task::Chat) else { return Ok(()) };
        keep(&self.0, |p| {
            let v = match &pick {
                TaskPick::Same => json!("same"),
                TaskPick::Off => json!("off"),
                TaskPick::Use { provider, model } => {
                    let Some(kind) = known(provider) else { return };
                    let c = if kind == ProviderKind::Cloud { CLOUD_ID.to_string() } else { count_id(p, kind) };
                    json!({ "connection": c, "model": model })
                }
            };
            p.tasks.insert(t.id().into(), v);
        })?;
        self.0.settings_sync();
        Ok(())
    }

    /// What was counted this month, for each provider asked or with its key here.
    pub fn quill_usage(&self) -> Vec<QuillUsage> {
        let p = Prefs::read(&self.0);
        let mut kinds = vec![ProviderKind::Nano, ProviderKind::Fake];
        kinds.extend(providers::cloud_kinds());
        kinds
            .into_iter()
            .filter_map(|k| {
                let id = count_id(&p, k);
                let (day, month) = (usage::today(&id), usage::this_month(&id));
                if month.is_empty() && !(k.needs_key() && key_of(&self.0, k).is_some()) {
                    return None;
                }
                let cost = usage::cost_text(&month).map(|c| if month.cost_estimated { tr!("quillset-usageset-est-month", cost = c.as_str()) } else { tr!("quillset-usageset-cost-month", by = provider_short(k), cost = c.as_str()) });
                let note = usage::price_note(&month, k).filter(|_| k.is_cloud());
                Some(QuillUsage { limit: p.limits.get(&id).copied().filter(|l| *l > 0), name: k.label().into(), local: !k.is_cloud(), today: day.tokens(), month: month.tokens(), cost, note, site: usage::console_url(k).map(Into::into), id })
            })
            .collect()
    }

    /// Say it once when a month passes of so many. `None`: never.
    pub fn set_quill_limit(&self, id: String, limit: Option<u64>) -> Result<()> {
        keep(&self.0, |p| {
            match limit.filter(|l| *l > 0) {
                Some(l) => p.limits.insert(id, l),
                None => p.limits.remove(&id),
            };
        })?;
        self.0.settings_sync();
        Ok(())
    }

    /// What is to be said when a limit has just been passed.
    pub fn quill_limit_passed(&self) -> Option<String> {
        let p = Prefs::read(&self.0);
        p.limits.iter().find_map(|(id, l)| {
            usage::limit_passed(id, *l)?;
            let name = p.conns.get(id).and_then(|c| known(c["provider"].as_str()?)).map_or_else(|| tr!("quillset-service-this-connection"), |k| k.label().to_string());
            Some(tr!("quillset-service-limit-passed", tokens = usage::thousands(*l), name = name.as_str()))
        })
    }
}

/// «1.200.000», as numbers are written here.
#[uniffi::export]
pub fn thousands(n: u64) -> String {
    usage::thousands(n)
}
