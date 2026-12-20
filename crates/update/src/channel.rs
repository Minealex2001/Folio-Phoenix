//! Channels (Estable, Beta, Nightly) and the build-time identity of this copy of Folio.
//!
//! Beta and Estable are the same installation («Folio», same data); Nightly is another app installed
//! side by side («Folio Nightly») with its own data folder, bundle id, single-instance key, autostart
//! entry and file-association id, so it never touches the notebooks of the other two.
//!
//! The identity is decided when Folio is compiled: `FOLIO_CHANNEL=nightly` at build time makes a
//! Nightly; anything else a release build of Folio. Debug builds are always «Folio (desarrollo)».

use serde::{Deserialize, Serialize};

/// A release channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    Stable,
    Beta,
    Nightly,
}

impl Channel {
    pub const ALL: [Channel; 3] = [Channel::Stable, Channel::Beta, Channel::Nightly];

    /// The id used in file names and the index (`stable`, `beta`, `nightly`).
    pub fn id(self) -> &'static str {
        match self {
            Channel::Stable => "stable",
            Channel::Beta => "beta",
            Channel::Nightly => "nightly",
        }
    }

    pub fn parse(s: &str) -> Option<Channel> {
        Channel::ALL.into_iter().find(|c| c.id().eq_ignore_ascii_case(s.trim()))
    }

    /// Name for the interface, in the current language (use [`Channel::id`] for logs).
    pub fn label(self) -> &'static str {
        match self {
            Channel::Stable => folio_i18n::tr_static!("store-update-channel-stable"),
            Channel::Beta => folio_i18n::tr_static!("store-update-channel-beta"),
            Channel::Nightly => folio_i18n::tr_static!("store-update-channel-nightly"),
        }
    }

    /// The channels whose releases a copy following `self` may install. A Beta also takes a newer
    /// Estable (an Estable is a Beta that held up); Estable and Nightly only take their own.
    pub fn sources(self) -> &'static [Channel] {
        match self {
            Channel::Stable => &[Channel::Stable],
            Channel::Beta => &[Channel::Beta, Channel::Stable],
            Channel::Nightly => &[Channel::Nightly],
        }
    }

    /// Which installation a channel's releases belong to.
    pub fn edition(self) -> Edition {
        match self {
            Channel::Stable | Channel::Beta => Edition::Main,
            Channel::Nightly => Edition::Nightly,
        }
    }
}

/// Which installation this binary is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Edition {
    /// «Folio»: Estable and Beta.
    Main,
    /// «Folio Nightly», installed apart with its own data.
    Nightly,
    /// A debug build («Folio (desarrollo)»): never updates itself.
    Dev,
}

/// Everything that keeps one installation apart from another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub edition: Edition,
    /// The app's name as people see it (window, tray, menus, installer).
    pub display_name: &'static str,
    /// macOS `CFBundleIdentifier`.
    pub bundle_id: &'static str,
    /// The folder under the system's local application data (`paths::data_dir`).
    pub data_dir_name: &'static str,
    /// Name of the autostart entry (Windows Run value, LaunchAgent label suffix, XDG file name).
    pub autostart_name: &'static str,
    /// The `.foliobackup` association id (Windows ProgID; the Linux desktop/MIME ids derive from it).
    pub prog_id: &'static str,
    /// The release channel this build follows when nothing was chosen.
    pub default_channel: Channel,
}

/// `FOLIO_CHANNEL` as it was when this crate was compiled (the release workflow sets it).
pub const BUILD_CHANNEL: Option<&str> = option_env!("FOLIO_CHANNEL");

const MAIN: Identity = Identity {
    edition: Edition::Main,
    display_name: "Folio",
    bundle_id: "app.folio",
    data_dir_name: "Folio2",
    autostart_name: "Folio",
    prog_id: "Folio.Backup",
    // Early access: people are on Beta (CLAUDE.md, «Distribución»).
    default_channel: Channel::Beta,
};

const NIGHTLY: Identity = Identity {
    edition: Edition::Nightly,
    display_name: "Folio Nightly",
    bundle_id: "app.folio.nightly",
    data_dir_name: "FolioNightly",
    autostart_name: "Folio Nightly",
    prog_id: "Folio.Backup.Nightly",
    default_channel: Channel::Nightly,
};

const DEV: Identity = Identity {
    edition: Edition::Dev,
    display_name: "Folio (desarrollo)",
    bundle_id: "app.folio.dev",
    data_dir_name: "FolioDev",
    autostart_name: "Folio (desarrollo)",
    prog_id: "Folio.Backup.Dev",
    default_channel: Channel::Nightly,
};

/// The identity of a given edition.
pub fn identity_of(edition: Edition) -> &'static Identity {
    match edition {
        Edition::Main => &MAIN,
        Edition::Nightly => &NIGHTLY,
        Edition::Dev => &DEV,
    }
}

/// The edition decided by the build: debug → Dev; `FOLIO_CHANNEL=nightly` → Nightly; else Main.
pub fn edition_for(debug: bool, build_channel: Option<&str>) -> Edition {
    if debug {
        Edition::Dev
    } else if build_channel.and_then(Channel::parse) == Some(Channel::Nightly) {
        Edition::Nightly
    } else {
        Edition::Main
    }
}

/// This binary's identity.
pub fn identity() -> &'static Identity {
    identity_of(edition_for(cfg!(debug_assertions), BUILD_CHANNEL))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nightly_never_shares_anything_with_the_main_installation() {
        let (m, n, d) = (identity_of(Edition::Main), identity_of(Edition::Nightly), identity_of(Edition::Dev));
        for (a, b) in [(m, n), (m, d), (n, d)] {
            assert_ne!(a.display_name, b.display_name);
            assert_ne!(a.bundle_id, b.bundle_id);
            assert_ne!(a.data_dir_name, b.data_dir_name);
            assert_ne!(a.autostart_name, b.autostart_name);
            assert_ne!(a.prog_id, b.prog_id);
        }
        assert_eq!(n.display_name, "Folio Nightly");
    }

    #[test]
    fn the_build_decides_the_edition() {
        assert_eq!(edition_for(true, Some("nightly")), Edition::Dev);
        assert_eq!(edition_for(false, Some("nightly")), Edition::Nightly);
        assert_eq!(edition_for(false, Some("Nightly ")), Edition::Nightly);
        assert_eq!(edition_for(false, Some("beta")), Edition::Main);
        assert_eq!(edition_for(false, None), Edition::Main);
        assert_eq!(identity().edition, edition_for(cfg!(debug_assertions), BUILD_CHANNEL));
    }

    #[test]
    fn beta_takes_stable_releases_but_not_the_other_way_round() {
        assert!(Channel::Beta.sources().contains(&Channel::Stable));
        assert!(!Channel::Stable.sources().contains(&Channel::Beta));
        assert_eq!(Channel::Nightly.sources(), &[Channel::Nightly]);
        assert_eq!(Channel::Beta.edition(), Channel::Stable.edition());
        assert_ne!(Channel::Nightly.edition(), Channel::Beta.edition());
        for c in Channel::ALL {
            assert_eq!(Channel::parse(c.id()), Some(c));
        }
    }
}
