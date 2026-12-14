//! The extension registry the app reads (`folio_core::extensions`): block types, `/` commands,
//! importers and exporters. Today it holds only Folio's own contributions; when extensions can
//! be installed, this is where the app's own registry will be handed out, and nothing that reads
//! it has to change.

use folio_core::extensions::Registry;

pub fn registry() -> &'static Registry {
    folio_core::extensions::builtin()
}
