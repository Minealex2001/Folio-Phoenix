//! Versions (SemVer) and which one this binary is.

use std::cmp::Ordering;
use std::fmt;

/// A SemVer version: `0.2.0`, `0.2.0-beta.1`, `0.2.0-nightly.202612110400`.
/// Pre-releases sort before their release (`0.2.0-beta.1 < 0.2.0`); build metadata is ignored.
#[derive(Clone, Debug)]
pub struct Version(semver::Version);

impl Version {
    pub fn parse(s: &str) -> Option<Version> {
        semver::Version::parse(s.trim().trim_start_matches('v')).ok().map(Version)
    }

    pub fn is_prerelease(&self) -> bool {
        !self.0.pre.is_empty()
    }
}

// As `cmp` says: the server's own version carries its commit, and the list's does not.
impl PartialEq for Version {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Version {}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.cmp_precedence(&other.0)
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// This binary's version: `FOLIO_VERSION` at build time (the release workflow sets it, e.g. for
/// Nightly `0.1.0-nightly.202612110400`), else the workspace version.
pub fn current_version_text() -> &'static str {
    option_env!("FOLIO_VERSION").filter(|s| !s.trim().is_empty()).unwrap_or(env!("CARGO_PKG_VERSION"))
}

pub fn current_version() -> Version {
    Version::parse(current_version_text()).expect("the build's version is SemVer")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn order_follows_semver() {
        assert!(v("0.2.0-beta.1") < v("0.2.0"));
        assert!(v("0.2.0-beta.2") < v("0.2.0-beta.10"));
        assert!(v("0.2.0") < v("0.2.1-beta.1"));
        assert!(v("0.1.0-nightly.202612110400") < v("0.1.0-nightly.202612120400"));
        assert_eq!(v("v1.2.3"), v("1.2.3"));
        assert_eq!(v("1.2.3+abc").cmp(&v("1.2.3+def")), Ordering::Equal);
        assert_eq!(v("0.1.0-nightly.202612110400+abc1234"), v("0.1.0-nightly.202612110400"));
        assert!(Version::parse("1.2").is_none());
        assert!(v("0.2.0-beta.1").is_prerelease());
        let _ = current_version();
    }
}
