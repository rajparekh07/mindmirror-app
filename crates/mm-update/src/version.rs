//! Versions, compared as numbers.

use std::fmt;

/// mindmirror's version: `major.minor.patch`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(pub [u32; 3]);

impl Version {
    /// Reads `1.2.3` and nothing else: no `v`, no `-beta`, no spaces, no leading zeros. The version
    /// goes into an address and onto the screen, so only digits and dots may be in it.
    pub fn parse(text: &str) -> Option<Version> {
        let mut parts = text.split('.');
        let mut next = || {
            let p = parts.next()?;
            let plain = p.bytes().all(|b| b.is_ascii_digit()) && (p == "0" || !p.starts_with('0'));
            plain.then(|| p.parse().ok()).flatten()
        };
        let version = Version([next()?, next()?, next()?]);
        parts.next().is_none().then_some(version)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c] = self.0;
        write!(f, "{a}.{b}.{c}")
    }
}

/// A macOS version as numbers: `13`, `13.0` or `15.2.1`.
fn macos(text: &str) -> Option<[u32; 3]> {
    let mut out = [0; 3];
    let mut parts = 0;
    for (i, p) in text.split('.').enumerate() {
        *out.get_mut(i)? = p.parse().ok()?;
        parts += 1;
    }
    (parts > 0).then_some(out)
}

/// Whether a macOS version reads as one.
pub fn is_macos(text: &str) -> bool {
    macos(text).is_some()
}

/// Whether macOS `have` is `least` or later. `None` when either can't be read.
pub fn macos_at_least(have: &str, least: &str) -> Option<bool> {
    Some(macos(have)? >= macos(least)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_as_numbers() {
        let v = |t: &str| Version::parse(t).unwrap();
        assert!(v("0.0.10") > v("0.0.9"));
        assert!(v("0.10.0") > v("0.9.99"));
        assert!(v("1.0.0") > v("0.99.99"));
        assert_eq!(v("1.20.3").to_string(), "1.20.3");
    }

    #[test]
    fn only_three_plain_numbers_are_a_version() {
        for bad in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "v1.2.3",
            "1.2.3-beta",
            "1.2.x",
            " 1.2.3",
            "1.2.3\n",
            "1..3",
            "01.2.3",
            "1.2.+3",
            "1.2.-3",
            "1.2.99999999999",
            "1.2.3/../../x",
        ] {
            assert_eq!(Version::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn macos_versions_compare_with_parts_left_out() {
        assert_eq!(macos_at_least("13.0", "13"), Some(true));
        assert_eq!(macos_at_least("15.2.1", "15.3"), Some(false));
        assert_eq!(macos_at_least("26.1", "13.0"), Some(true));
        assert_eq!(macos_at_least("", "13.0"), None);
        assert_eq!(macos_at_least("13.0", "later"), None);
    }
}
