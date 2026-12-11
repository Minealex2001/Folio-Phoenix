//! What to offer, given what is installed, the channel followed and the verified indexes.
//!
//! - Only a newer version is offered. Moving to a lower channel (Beta → Estable) never downgrades:
//!   Folio waits until that channel reaches the installed version.
//! - A Beta also takes a newer Estable; Estable takes only Estable; Nightly only Nightly.
//! - Following a channel of the other installation (Nightly from Folio, or Estable/Beta from Folio
//!   Nightly) offers to install that app *apart*: it never replaces this one nor touches its data.

use crate::channel::{Channel, Edition};
use crate::index::{Asset, ReleaseIndex};
use crate::version::Version;

/// A release that can be installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub index: ReleaseIndex,
    pub version: Version,
    pub asset: Asset,
    pub platform: String,
    /// Installs the other app next to this one instead of updating this one.
    pub side_install: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    UpToDate,
    /// The channel followed has no release published yet (e.g. Estable during early access).
    NothingPublished,
    Available(Offer),
    /// The channel followed is behind the installed version (after moving to a lower channel):
    /// nothing is installed until it catches up.
    WaitForChannel { installed: Version, channel_latest: Version },
    /// The newest release has nothing for this system.
    NoAssetForPlatform { version: Version },
}

/// `indexes` must already be verified, each for the channel it says.
pub fn decide(installed: &Version, edition: Edition, followed: Channel, indexes: &[ReleaseIndex], platform: &str) -> Decision {
    let best = indexes
        .iter()
        .filter(|i| followed.sources().contains(&i.channel))
        .filter_map(|i| i.parsed_version().ok().map(|v| (v, i)))
        .max_by(|a, b| a.0.cmp(&b.0));
    let Some((version, index)) = best else { return Decision::NothingPublished };
    let side_install = followed.edition() != edition;
    if !side_install {
        if version < *installed {
            return Decision::WaitForChannel { installed: installed.clone(), channel_latest: version };
        }
        if version == *installed {
            return Decision::UpToDate;
        }
    }
    match index.assets.get(platform) {
        Some(a) => Decision::Available(Offer { index: index.clone(), version, asset: a.clone(), platform: platform.into(), side_install }),
        None => Decision::NoAssetForPlatform { version },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::current_platform;
    use crate::index::tests::sample;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    fn offered(d: &Decision) -> Option<String> {
        match d {
            Decision::Available(o) => Some(o.version.to_string()),
            _ => None,
        }
    }

    #[test]
    fn a_newer_version_is_offered_and_the_same_is_not() {
        let p = current_platform();
        let idx = [sample(Channel::Stable, "0.2.0", 1)];
        assert_eq!(offered(&decide(&v("0.1.0"), Edition::Main, Channel::Stable, &idx, &p)), Some("0.2.0".into()));
        assert_eq!(decide(&v("0.2.0"), Edition::Main, Channel::Stable, &idx, &p), Decision::UpToDate);
    }

    #[test]
    fn downgrade_is_refused_when_moving_to_a_lower_channel() {
        let p = current_platform();
        let idx = [sample(Channel::Stable, "0.2.0", 1), sample(Channel::Beta, "0.3.0-beta.2", 1)];
        // On Beta 0.3.0-beta.2, switching to Estable (0.2.0): wait, never install 0.2.0.
        let d = decide(&v("0.3.0-beta.2"), Edition::Main, Channel::Stable, &idx, &p);
        assert_eq!(d, Decision::WaitForChannel { installed: v("0.3.0-beta.2"), channel_latest: v("0.2.0") });
        // Once Estable reaches 0.3.0 it is offered.
        let idx = [sample(Channel::Stable, "0.3.0", 2)];
        assert_eq!(offered(&decide(&v("0.3.0-beta.2"), Edition::Main, Channel::Stable, &idx, &p)), Some("0.3.0".into()));
    }

    #[test]
    fn beta_takes_the_newest_of_beta_and_stable() {
        let p = current_platform();
        let idx = [sample(Channel::Stable, "0.3.0", 1), sample(Channel::Beta, "0.3.0-beta.4", 1)];
        assert_eq!(offered(&decide(&v("0.3.0-beta.4"), Edition::Main, Channel::Beta, &idx, &p)), Some("0.3.0".into()));
        let idx = [sample(Channel::Stable, "0.3.0", 1), sample(Channel::Beta, "0.4.0-beta.1", 1)];
        assert_eq!(offered(&decide(&v("0.3.0"), Edition::Main, Channel::Beta, &idx, &p)), Some("0.4.0-beta.1".into()));
        // Estable never takes a Beta.
        assert_eq!(decide(&v("0.3.0"), Edition::Main, Channel::Stable, &idx, &p), Decision::UpToDate);
    }

    #[test]
    fn the_other_installation_is_offered_apart() {
        let p = current_platform();
        let idx = [sample(Channel::Nightly, "0.1.0-nightly.202612110400", 1)];
        let d = decide(&v("0.3.0"), Edition::Main, Channel::Nightly, &idx, &p);
        match d {
            Decision::Available(o) => assert!(o.side_install),
            other => panic!("{other:?}"),
        }
        // A Nightly following Nightly updates itself.
        let d = decide(&v("0.1.0-nightly.202612100400"), Edition::Nightly, Channel::Nightly, &idx, &p);
        assert!(matches!(d, Decision::Available(ref o) if !o.side_install));
    }

    #[test]
    fn a_channel_with_nothing_published_says_so() {
        let idx = [sample(Channel::Beta, "0.2.0-beta.1", 1)];
        assert_eq!(decide(&v("0.1.0"), Edition::Main, Channel::Stable, &idx, &current_platform()), Decision::NothingPublished);
    }

    #[test]
    fn missing_platform_is_said() {
        let idx = [sample(Channel::Stable, "0.2.0", 1)];
        assert_eq!(
            decide(&v("0.1.0"), Edition::Main, Channel::Stable, &idx, "plan9-mips"),
            Decision::NoAssetForPlatform { version: v("0.2.0") }
        );
    }
}
