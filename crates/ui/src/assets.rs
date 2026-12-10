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
    let fonts = FONT_FILES.iter().map(|b| Cow::Borrowed(*b)).collect();
    if let Err(e) = cx.text_system().add_fonts(fonts) {
        eprintln!("[folio-ui] could not register the bundled fonts: {e:#}");
    }
}

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(crate::icon::icon_bytes(path).map(Cow::Borrowed))
    }

    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(crate::IconName::ALL.iter().map(|i| SharedString::from(i.path())).collect())
    }
}
