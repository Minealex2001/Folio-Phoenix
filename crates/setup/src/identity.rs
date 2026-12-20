//! Which Folio this installer installs: Folio or Folio Nightly, fixed when it is compiled with `FOLIO_CHANNEL`, the
//! same way `folio.exe` decides it (crates/update/src/channel.rs). A test checks the names against that file.
//!
//! Unlike `folio.exe`, a debug build of the installer is not a separate «desarrollo» edition: it installs Folio (or
//! Folio Nightly with `FOLIO_CHANNEL=nightly`), so it can be tried with what the release builds.

/// Everything that keeps the two installations apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    /// `main` or `nightly` (`install.json`'s `channel`).
    pub channel: &'static str,
    /// What people see: window, shortcuts, «Aplicaciones».
    pub title: &'static str,
    /// The `AppId` Inno Setup used (without its `_is1`): the key of the entry in «Aplicaciones».
    pub app_id: &'static str,
    /// The `.foliobackup` association Folio writes (`file_assoc.rs`).
    pub prog_id: &'static str,
    /// The value under `…\CurrentVersion\Run` Folio writes (`autostart.rs`).
    pub autostart_name: &'static str,
    /// Folio's data folder under `%LOCALAPPDATA%` (never touched; read for the language and «Abrir la carpeta»).
    pub data_dir_name: &'static str,
}

pub const MAIN: Identity = Identity {
    channel: "main",
    title: "Folio",
    app_id: "{6F0B1C6E-3C1B-4B7B-9E5E-F0110B4C0001}",
    prog_id: "Folio.Backup",
    autostart_name: "Folio",
    data_dir_name: "Folio2",
};

pub const NIGHTLY: Identity = Identity {
    channel: "nightly",
    title: "Folio Nightly",
    app_id: "{6F0B1C6E-3C1B-4B7B-9E5E-F0110B4C0002}",
    prog_id: "Folio.Backup.Nightly",
    autostart_name: "Folio Nightly",
    data_dir_name: "FolioNightly",
};

/// `FOLIO_CHANNEL` as it was when this crate was compiled.
pub const BUILD_CHANNEL: Option<&str> = option_env!("FOLIO_CHANNEL");

pub fn identity_for(channel: Option<&str>) -> &'static Identity {
    if channel.is_some_and(|c| c.trim().eq_ignore_ascii_case("nightly")) {
        &NIGHTLY
    } else {
        &MAIN
    }
}

/// This installer's identity.
pub fn identity() -> &'static Identity {
    identity_for(BUILD_CHANNEL)
}

/// The version being installed: the workspace version, or `FOLIO_VERSION` when the release workflow sets it
/// (nightlies: `0.1.0-nightly.2026…`), as `folio.exe` reports it.
pub fn version() -> &'static str {
    match option_env!("FOLIO_VERSION") {
        Some(v) if !v.trim().is_empty() => v,
        _ => env!("CARGO_PKG_VERSION"),
    }
}

/// The key of Folio's entry in «Aplicaciones» (HKCU, no administrator rights):
/// <https://learn.microsoft.com/en-us/windows/win32/msi/uninstall-registry-key>.
pub fn uninstall_key(id: &Identity) -> String {
    format!(
        r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{}",
        id.app_id
    )
}

/// The key Inno Setup wrote for the same app (`<AppId>_is1`).
pub fn inno_key(id: &Identity) -> String {
    format!(
        r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{}_is1",
        id.app_id
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_update::channel::{Edition, identity_of};

    #[test]
    fn names_match_folio_itself() {
        for (ours, edition) in [(&MAIN, Edition::Main), (&NIGHTLY, Edition::Nightly)] {
            let theirs = identity_of(edition);
            assert_eq!(ours.title, theirs.display_name);
            assert_eq!(ours.prog_id, theirs.prog_id);
            assert_eq!(ours.autostart_name, theirs.autostart_name);
            assert_eq!(ours.data_dir_name, theirs.data_dir_name);
        }
        assert_eq!(identity_for(Some("Nightly")).title, "Folio Nightly");
        assert_eq!(identity_for(Some("beta")).title, "Folio");
        assert_eq!(identity_for(None).channel, "main");
    }

    #[test]
    fn keys_are_innos_without_is1() {
        // tools/windows/folio.iss: AppId={{6F0B1C6E-…-F0110B4C0001} (the doubled brace is Inno's escape).
        assert_eq!(
            uninstall_key(&MAIN),
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{6F0B1C6E-3C1B-4B7B-9E5E-F0110B4C0001}"
        );
        assert!(inno_key(&NIGHTLY).ends_with("{6F0B1C6E-3C1B-4B7B-9E5E-F0110B4C0002}_is1"));
    }
}
