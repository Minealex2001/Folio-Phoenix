//! How each person is written to (`folio_quill::reach`), and the city of what is asked.

use folio_i18n::tr;
use folio_quill::reach::{self, Reach, Via};

use super::{Prefs, keep};
use crate::{City, Folio, Inner, Problem, Result, lock};

/// By what somebody is written to: it is asked once.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct QuillReach {
    /// As it is said when asking.
    pub name: String,
    pub number: Option<String>,
    pub via: Via,
}

impl From<&Reach> for QuillReach {
    fn from(r: &Reach) -> Self {
        Self { name: r.name.clone(), number: r.number.clone(), via: r.via }
    }
}

/// The city of the questions about what is near, as the app said it ([`Folio::set_quill_city`]).
pub(super) fn city(me: &Inner) -> Option<String> {
    lock(&me.quill_city).clone()
}

#[uniffi::export]
impl Folio {
    /// By their names.
    pub fn quill_reach(&self) -> Vec<QuillReach> {
        Prefs::read(&self.0).reach.iter().map(QuillReach::from).collect()
    }

    /// `None`: it has to be asked by what.
    pub fn quill_reach_of(&self, name: String) -> Option<QuillReach> {
        reach::find(&Prefs::read(&self.0).reach, &name).map(QuillReach::from)
    }

    /// It is not asked again.
    pub fn set_quill_reach(&self, to: QuillReach) -> Result<()> {
        let Some(r) = Reach::new(&to.name, to.number.as_deref(), to.via) else { return Err(Problem::Other { text: tr!("quillcore-reach-nobody") }) };
        keep(&self.0, |p| reach::put(&mut p.reach, r))?;
        self.0.settings_sync();
        Ok(())
    }

    pub fn forget_quill_reach(&self, name: String) -> Result<()> {
        keep(&self.0, |p| {
            reach::forget(&mut p.reach, &name);
        })?;
        self.0.settings_sync();
        Ok(())
    }

    /// The city of the questions, only its name: it is neither kept nor written down, so the app says it each time it
    /// starts. `None`: nobody has said ([`super::QuillCard::needs_place`]). Empty: the person would rather not, and it is
    /// not asked for.
    pub fn set_quill_city(&self, name: Option<String>) {
        *lock(&self.0.quill_city) = name.map(|n| n.trim().to_string());
    }

    pub fn quill_city(&self) -> Option<String> {
        city(&self.0)
    }
}

/// The nearest city, looked for in the phone: nobody is told where it is. `None`: there is none near.
#[uniffi::export]
pub fn city_near(lat: f64, lon: f64) -> Option<City> {
    folio_weather::nearest(lat, lon).map(|p| City { sub: p.whereabouts(), place: p.to_json().to_string(), name: p.name })
}
