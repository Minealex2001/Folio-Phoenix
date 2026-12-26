//! Embedded assets: icons (served through `AssetSource`) and the bundled fonts
//! (registered with the text system by [`register_fonts`]).

use std::borrow::Cow;

use anyhow::Result;
use gpui::{App, AssetSource, SharedString};

/// Inter and Source Serif 4, variable TrueType, SIL OFL 1.1 (licences next to the files).
const FONT_FILES: [&[u8]; 4] = [
    include_bytes!("../assets/fonts/InterVariable.ttf"),
    include_bytes!("../assets/fonts/InterVariable-Italic.ttf"),
    include_bytes!("../assets/fonts/SourceSerif4Variable-Roman.ttf"),
    include_bytes!("../assets/fonts/SourceSerif4Variable-Italic.ttf"),
];

/// Register the bundled fonts with the text system. Call before building the tokens.
pub fn register_fonts(cx: &App) {
    // A browser does not lend the letters of the computer: Folio takes the monospaced one too.
    #[cfg(target_arch = "wasm32")]
    const MONO: &[&[u8]] = &[include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf")];
    #[cfg(not(target_arch = "wasm32"))]
    const MONO: &[&[u8]] = &[];
    // There, and on Linux, a variable font is only drawn at its usual weight: bold needs a font of its own (tools/fonts).
    #[cfg(not(any(windows, target_os = "macos")))]
    const WEIGHTS: &[&[u8]] = &[
        include_bytes!("../assets/fonts/Inter-Medium.ttf"),
        include_bytes!("../assets/fonts/Inter-SemiBold.ttf"),
        include_bytes!("../assets/fonts/Inter-Bold.ttf"),
        include_bytes!("../assets/fonts/Inter-BoldItalic.ttf"),
    ];
    #[cfg(any(windows, target_os = "macos"))]
    const WEIGHTS: &[&[u8]] = &[];
    let fonts = FONT_FILES.iter().chain(MONO).chain(WEIGHTS).map(|b| Cow::Borrowed(*b)).collect();
    if let Err(e) = cx.text_system().add_fonts(fonts) {
        eprintln!("[folio-ui] could not register the bundled fonts: {e:#}");
    }
}

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(crate::icon::icon_bytes(path).or_else(|| engine_logo(path)).map(Cow::Borrowed))
    }

    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(crate::IconName::ALL.iter().map(|i| SharedString::from(i.path())).collect())
    }
}

/// Search-engine logos (full colour, so draw them with `img("search-engines/<id>.svg")`, not `svg()`).
/// Sources and trademark note: `assets/search-engines/SOURCES.md`.
macro_rules! engine_logos {
    ($($id:literal),*) => {
        #[cfg(test)]
        const ENGINE_LOGO_IDS: &[&str] = &[$($id),*];
        fn engine_logo(path: &str) -> Option<&'static [u8]> {
            Some(match path.strip_prefix("search-engines/")?.strip_suffix(".svg")? {
                $($id => include_bytes!(concat!("../assets/search-engines/", $id, ".svg")),)*
                _ => return None,
            })
        }
    };
}

engine_logos!(
    "mojeek", "qwant", "good", "metager", "swisscows", "startpage", "ecosia", "lilo", "brave", "duckduckgo", "kagi",
    "searxng", "google", "bing", "yahoo", "yandex", "baidu", "marginalia", "seznam", "naver", "coccoc", "perplexity", "chatgpt", "you", "phind", "copilot", "staan", "linkup", "tavily", "exa"
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_engine_logo_loads_and_looks_like_svg() {
        assert_eq!(ENGINE_LOGO_IDS.len(), 30);
        for id in ENGINE_LOGO_IDS {
            let b = Assets.load(&format!("search-engines/{id}.svg")).unwrap().unwrap_or_else(|| panic!("{id}: missing"));
            let t = std::str::from_utf8(&b).unwrap();
            assert!(t.trim_start().starts_with("<svg"), "{id}: not an svg");
            assert!(t.contains("viewBox="), "{id}: no viewBox");
            assert!(!t.contains("<script"), "{id}: script");
        }
    }
}
