//! Folio's interface languages: Spanish, English, Catalan, Basque, Galician and Portuguese.
//!
//! Every text the user reads comes from a Fluent file in `locales/<lang>/<area>.ftl`, looked up with
//! [`tr!`]. Rules (the tests at the end enforce them):
//!
//! - Every message exists in every language, with the same `$variables`.
//! - The ids of `<area>.ftl` start with `<area>-` (so files never collide); `common.ftl` holds the
//!   words many screens share («Cancelar», «Guardar», month names…).
//! - Every `tr!("id")` / `tr_static!("id")` written in the workspace names a message that exists.
//! - Counts go in as numbers (`tr!("tasks-left", count = n)`) so plurals work; decimals go in already
//!   formatted with [`decimal`] (Fluent's own number formatting does not know the decimal comma).
//!
//! The language is global and can change while Folio runs ([`set_lang`]); views read it again on their
//! next render. Code that needs per-language data that is not a text (parsing «mañana» and «tomorrow»,
//! word lists) asks [`lang`].
//!
//! The log is not translated: it stays in English (see `folio-log`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};

use fluent_bundle::concurrent::FluentBundle;
use fluent_bundle::{FluentArgs, FluentResource, FluentValue};

mod files {
    include!(concat!(env!("OUT_DIR"), "/files.rs"));
}

pub use fluent_bundle::FluentValue as Value;

/// An interface language.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lang {
    Es,
    En,
    Ca,
    Eu,
    Gl,
    Pt,
}

impl Lang {
    /// Every language Folio ships, in the order the selector shows them.
    pub const ALL: [Lang; 6] = [Lang::Es, Lang::En, Lang::Ca, Lang::Eu, Lang::Gl, Lang::Pt];

    /// The code stored in the settings and used for the `locales/<code>` folder.
    pub fn code(self) -> &'static str {
        match self {
            Lang::Es => "es",
            Lang::En => "en",
            Lang::Ca => "ca",
            Lang::Eu => "eu",
            Lang::Gl => "gl",
            Lang::Pt => "pt",
        }
    }

    /// `"es"`, `"es-ES"`, `"en_GB.UTF-8"`… → the language; `None` for one Folio does not ship.
    pub fn from_code(code: &str) -> Option<Lang> {
        let c = code.trim().to_ascii_lowercase();
        let primary = c.split(['-', '_', '.', '@']).next().unwrap_or("");
        Lang::ALL.into_iter().find(|l| l.code() == primary)
    }

    /// The language's name in itself («Español», «English»): what the selector shows.
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::Es => "Español",
            Lang::En => "English",
            Lang::Ca => "Català",
            Lang::Eu => "Euskara",
            Lang::Gl => "Galego",
            Lang::Pt => "Português",
        }
    }

    /// The language's name in English («Catalan»): what a model is told.
    pub fn english_name(self) -> &'static str {
        match self {
            Lang::Es => "Spanish",
            Lang::En => "English",
            Lang::Ca => "Catalan",
            Lang::Eu => "Basque",
            Lang::Gl => "Galician",
            Lang::Pt => "Portuguese",
        }
    }

    fn index(self) -> u8 {
        self as u8
    }

    fn from_index(i: u8) -> Lang {
        Lang::ALL.get(i as usize).copied().unwrap_or(Lang::Es)
    }
}

/// Spanish until [`set_lang`] says otherwise (tests that never set it read Spanish).
static CURRENT: AtomicU8 = AtomicU8::new(0);

/// The language texts are read in now.
pub fn lang() -> Lang {
    Lang::from_index(CURRENT.load(Ordering::Relaxed))
}

/// Changes the interface language. Views pick it up on their next render; the app refreshes its
/// windows and rebuilds its menus after calling this.
pub fn set_lang(lang: Lang) {
    CURRENT.store(lang.index(), Ordering::Relaxed);
}

/// Spanish unless [`set_names_lang`] says otherwise: installations from before English existed made
/// their folders in Spanish.
static NAMES: AtomicU8 = AtomicU8::new(0);

/// The language of the names Folio gives to what it keeps outside a notebook and finds again by name
/// (the backups folder, the reports folder, quick-unlock entries in the system keychain). Fixed once
/// per installation: changing the interface language never renames them, or Folio would lose them.
pub fn names_lang() -> Lang {
    Lang::from_index(NAMES.load(Ordering::Relaxed))
}

/// Sets [`names_lang`] (the app does it once at startup, from `settings.json`).
pub fn set_names_lang(lang: Lang) {
    NAMES.store(lang.index(), Ordering::Relaxed);
}

/// The text of message `id` in [`names_lang`]. Prefer the [`tr_name!`] macro.
pub fn tr_name(id: &str, args: Option<&FluentArgs>) -> String {
    tr_in(names_lang(), id, args)
}

/// The system's language when Folio ships it, English otherwise.
pub fn system_lang() -> Lang {
    sys_locale::get_locales().find_map(|l| Lang::from_code(&l)).unwrap_or(Lang::En)
}

/// The system's own locale as it writes it («es-ES»), for what depends on the country and not on the language.
pub fn system_locale() -> Option<String> {
    sys_locale::get_locale()
}

/// What the settings store (`Some("es")`, `Some("en")`… or nothing for «the system's») → the language.
pub fn resolve(stored: Option<&str>) -> Lang {
    stored.and_then(Lang::from_code).unwrap_or_else(system_lang)
}

/// Picks one of two values by the current language: for data that is not a text (the decimal comma, the kind of
/// quotes…), where every language of Folio but English does as Spanish. Texts go in the `.ftl` files.
pub fn pick<T>(rest: T, en: T) -> T {
    if lang() == Lang::En { en } else { rest }
}

const MONTH_IDS: [&str; 12] = [
    "common-month-1", "common-month-2", "common-month-3", "common-month-4", "common-month-5", "common-month-6", "common-month-7",
    "common-month-8", "common-month-9", "common-month-10", "common-month-11", "common-month-12",
];

/// `10 de diciembre de 2026` / `December 10, 2026`, for the days since 1970.
pub fn date(days: i64) -> String {
    // Civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    let month = tr(MONTH_IDS[(m - 1) as usize]);
    tr!("common-date-day-month-year", day = d, month = month.as_str(), year = y)
}

/// A decimal number as the current language writes it: `1,5` / `1.5`.
pub fn decimal(x: f64, digits: usize) -> String {
    decimal_in(lang(), x, digits)
}

/// [`decimal`] for a given language.
pub fn decimal_in(lang: Lang, x: f64, digits: usize) -> String {
    let s = format!("{x:.digits$}");
    if lang == Lang::En { s } else { s.replace('.', ",") }
}

/// A text somebody keeps (the hint of a field made long ago) that follows the interface when its language changes.
/// Only whole messages without variables are found again; anything else stays as it was written.
pub struct Kept {
    text: String,
    lang: Lang,
}

impl Kept {
    pub fn new(text: impl Into<String>) -> Kept {
        Kept { text: text.into(), lang: lang() }
    }

    /// The text in the language of now. Costs a comparison unless the language has just changed.
    pub fn now(&mut self) -> &str {
        let now = lang();
        if now != self.lang {
            if let Some(t) = again(&self.text, self.lang, now) {
                self.text = t;
            }
            self.lang = now;
        }
        &self.text
    }
}

/// The message that reads `text` in `from`, in `to`.
fn again(text: &str, from: Lang, to: Lang) -> Option<String> {
    let of = files::FILES.iter().filter(|(l, ..)| *l == from.code());
    let id = of.flat_map(|(.., t)| t.lines()).filter_map(|l| l.split_once(" = ")).find(|(id, t)| *t == text && !id.starts_with(['#', '-', ' ']))?.0;
    Some(tr_in(to, id, None))
}

/// The texts of `lang`, read the first time one is asked for.
fn bundle(lang: Lang) -> &'static FluentBundle<FluentResource> {
    static B: [OnceLock<FluentBundle<FluentResource>>; Lang::ALL.len()] = [const { OnceLock::new() }; Lang::ALL.len()];
    B[lang.index() as usize].get_or_init(|| {
        let id: unic_langid::LanguageIdentifier = lang.code().parse().expect("language id");
        let mut bundle = FluentBundle::new_concurrent(vec![id]);
        // No Unicode isolation marks around variables: they show up as boxes in some fonts.
        bundle.set_use_isolating(false);
        for (l, _stem, text) in files::FILES {
            if *l != lang.code() {
                continue;
            }
            let res = FluentResource::try_new(text.to_string()).unwrap_or_else(|(r, _)| r);
            // A message defined twice keeps the first: the tests reject duplicates.
            let _ = bundle.add_resource(res);
        }
        bundle
    })
}

fn format_in(lang: Lang, id: &str, args: Option<&FluentArgs>) -> Option<String> {
    let bundle = bundle(lang);
    let msg = bundle.get_message(id)?;
    let pattern = msg.value()?;
    let mut errors = Vec::new();
    Some(bundle.format_pattern(pattern, args, &mut errors).into_owned())
}

/// The text of message `id` in `lang`, with `args`. Falls back to Spanish, then to the id itself
/// (the tests make sure neither happens).
pub fn tr_in(lang: Lang, id: &str, args: Option<&FluentArgs>) -> String {
    format_in(lang, id, args).or_else(|| format_in(Lang::Es, id, args)).unwrap_or_else(|| id.to_string())
}

/// The text of message `id` in the current language. Prefer the [`tr!`] macro.
pub fn tr(id: &str) -> String {
    tr_in(lang(), id, None)
}

/// The text of message `id` with arguments. Prefer the [`tr!`] macro.
pub fn tr_args(id: &str, args: &FluentArgs) -> String {
    tr_in(lang(), id, Some(args))
}

/// Whether message `id` exists (for ids built at run time, such as `common-month-{n}`).
pub fn has(id: &str) -> bool {
    bundle(Lang::Es).has_message(id)
}

/// The text of a message without arguments as `&'static str`, for places that need one (labels in
/// `const` tables turned into functions, `SharedString::new_static`…). Each (language, id) is leaked
/// once, so memory stays bounded by the number of messages.
pub fn tr_static(id: &'static str) -> &'static str {
    static CACHE: OnceLock<Mutex<HashMap<(Lang, &'static str), &'static str>>> = OnceLock::new();
    let lang = lang();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut map = cache.lock().unwrap_or_else(|e| e.into_inner());
    *map.entry((lang, id)).or_insert_with(|| Box::leak(tr_in(lang, id, None).into_boxed_str()))
}

/// Turns a value into a Fluent argument: integers become numbers (plurals work on them); text stays
/// text. Floats are numbers too, but write decimals with [`decimal`] and pass the string.
pub trait IntoArg {
    fn into_arg(self) -> FluentValue<'static>;
}

macro_rules! int_arg {
    ($($t:ty),*) => {$(
        impl IntoArg for $t {
            fn into_arg(self) -> FluentValue<'static> {
                FluentValue::from(self)
            }
        }
        impl IntoArg for &$t {
            fn into_arg(self) -> FluentValue<'static> {
                FluentValue::from(*self)
            }
        }
    )*};
}
int_arg!(i8, i16, i32, i64, isize, u8, u16, u32, u64, usize, f32, f64);

impl IntoArg for String {
    fn into_arg(self) -> FluentValue<'static> {
        FluentValue::from(self)
    }
}
impl IntoArg for &String {
    fn into_arg(self) -> FluentValue<'static> {
        FluentValue::from(self.clone())
    }
}
impl IntoArg for &str {
    fn into_arg(self) -> FluentValue<'static> {
        FluentValue::from(self.to_string())
    }
}
impl IntoArg for &&str {
    fn into_arg(self) -> FluentValue<'static> {
        FluentValue::from(self.to_string())
    }
}
impl IntoArg for std::borrow::Cow<'_, str> {
    fn into_arg(self) -> FluentValue<'static> {
        FluentValue::from(self.into_owned())
    }
}
impl IntoArg for char {
    fn into_arg(self) -> FluentValue<'static> {
        FluentValue::from(self.to_string())
    }
}

#[doc(hidden)]
pub fn __arg<T: IntoArg>(v: T) -> FluentValue<'static> {
    v.into_arg()
}

#[doc(hidden)]
pub use fluent_bundle::FluentArgs as __FluentArgs;

/// The text of a message in the current language, as a `String`.
///
/// ```
/// # use folio_i18n::tr;
/// let a = tr!("common-cancel");
/// let b = tr!("common-items", count = 3);
/// ```
/// Argument names are written as Rust identifiers; `snake_case` names become `$snake_case` in the
/// `.ftl` file. Values: integers (counts, for plurals), `&str`/`String`, `char`. Anything else, format
/// it first (`x.to_string()`, [`decimal`]).
#[macro_export]
macro_rules! tr {
    ($id:literal $(,)?) => {
        $crate::tr($id)
    };
    ($id:literal, $($name:ident = $value:expr),+ $(,)?) => {{
        let mut args = $crate::__FluentArgs::new();
        $( args.set(stringify!($name).trim_start_matches("r#"), $crate::__arg($value)); )+
        $crate::tr_args($id, &args)
    }};
}

/// [`tr_static`] as a macro, so the id is checked by the tests like `tr!`'s.
#[macro_export]
macro_rules! tr_static {
    ($id:literal $(,)?) => {
        $crate::tr_static($id)
    };
}

/// [`tr!`] in [`names_lang`]: for the names of folders and keychain entries Folio finds again by name.
#[macro_export]
macro_rules! tr_name {
    ($id:literal $(,)?) => {
        $crate::tr_name($id, None)
    };
    ($id:literal, $($name:ident = $value:expr),+ $(,)?) => {{
        let mut args = $crate::__FluentArgs::new();
        $( args.set(stringify!($name).trim_start_matches("r#"), $crate::__arg($value)); )+
        $crate::tr_name($id, Some(&args))
    }};
}

#[cfg(test)]
mod tests;
