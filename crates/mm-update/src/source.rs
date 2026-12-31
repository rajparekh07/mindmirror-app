//! Where updates come from: the releases of mindmirror's public repository.
//!
//! Each release holds `mindmirror.dmg`, the same file the web page offers, and beside it
//! `mindmirror-update.json`, which `scripts/release-mac.sh` writes:
//!
//! ```json
//! { "version": "0.0.2", "min_macos": "13.0", "size": 21034567 }
//! ```
//!
//! The newest release's facts are at one fixed address. The download's address is put together from
//! the version, never read from the file. Nothing here is trusted beyond that: see
//! [`crate::genuine`].

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::tools::{LOOK, start};
use crate::version::is_macos;
use crate::{Error, GO_ON, Offer, Updater, Version};

/// The facts published with a release.
pub(crate) const FACTS: &str = "mindmirror-update.json";
/// The download.
pub(crate) const IMAGE: &str = "mindmirror.dmg";

/// Where releases are.
#[cfg(not(feature = "try-updates"))]
pub const RELEASES: &str = "https://github.com/rajparekhinc/mindmirror-app/releases";
/// A build for trying an update: this Mac itself, on one fixed port.
#[cfg(feature = "try-updates")]
pub const RELEASES: &str = "http://127.0.0.1:8765/releases";

/// The facts are a line of text; anything longer isn't them.
const FACTS_MAX: u64 = 16 * 1024;
/// No mindmirror is this big.
const IMAGE_MAX: u64 = 1024 * 1024 * 1024;

pub(crate) struct Source {
    /// The releases' address, without a slash at its end.
    releases: String,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Published {
    pub version: Version,
    pub min_macos: String,
    pub size: u64,
}

impl Published {
    pub fn read(text: &str) -> Result<Published, Error> {
        #[derive(Deserialize)]
        struct Raw {
            version: String,
            min_macos: String,
            size: u64,
        }
        let raw: Raw = serde_json::from_str(text).map_err(|e| Error::Unreadable(e.to_string()))?;
        let bad = |what: &str| Error::Unreadable(format!("its {what} doesn't read as one"));
        let version = Version::parse(&raw.version).ok_or_else(|| bad("version"))?;
        if !is_macos(&raw.min_macos) {
            return Err(bad("macOS version"));
        }
        if raw.size == 0 || raw.size > IMAGE_MAX {
            return Err(bad("size"));
        }
        Ok(Published {
            version,
            min_macos: raw.min_macos,
            size: raw.size,
        })
    }
}

impl Source {
    pub fn releases() -> Source {
        Source {
            releases: RELEASES.to_owned(),
        }
    }

    #[cfg(feature = "testing")]
    pub fn fake(address: &str) -> Source {
        Source {
            releases: address.to_owned(),
        }
    }

    /// The newest release's facts.
    pub fn newest(&self, up: &Updater) -> Result<Published, Error> {
        let address = format!("{}/latest/download/{FACTS}", self.releases);
        let args = self.curl_args(&address, FACTS_MAX, Duration::from_secs(60));
        let ran = up.tools.run(&up.tools.curl, args, &GO_ON)?;
        if !ran.worked {
            eprintln!("mindmirror: can't look for updates: {}", ran.err.trim());
            return Err(Error::Offline);
        }
        Published::read(&ran.out)
    }

    /// Downloads `offer`'s disk image to `to`.
    pub fn download(
        &self,
        up: &Updater,
        offer: &Offer,
        to: &Path,
        stop: &AtomicBool,
        progress: &dyn Fn(u64),
    ) -> Result<(), Error> {
        let address = format!(
            "{}/download/mindmirror-{}/{IMAGE}",
            self.releases, offer.version
        );
        let mut args = self.curl_args(&address, offer.size, Duration::from_secs(3600));
        // Stalled for a minute: give up.
        args.extend(["--speed-limit", "1", "--speed-time", "60"].map(String::from));
        let mut args: Vec<std::ffi::OsString> = args.into_iter().map(Into::into).collect();
        args.push("--output".into());
        args.push(to.into());

        let here = || std::fs::metadata(to).map_or(0, |m| m.len());
        let mut curl = start(&up.tools.curl, args)?;
        let mut told = Instant::now();
        let status = loop {
            if let Some(status) = curl.finished()? {
                break status;
            }
            if stop.load(Ordering::Relaxed) {
                return Err(Error::Stopped);
            }
            // A server that sends more than it said doesn't get to fill the disk.
            if here() > offer.size {
                return Err(Error::Cut);
            }
            if told.elapsed() > Duration::from_millis(200) {
                told = Instant::now();
                progress(here());
            }
            std::thread::sleep(LOOK);
        };
        let ran = curl.ran(status);
        if !ran.worked {
            eprintln!(
                "mindmirror: the update's download failed: {}",
                ran.err.trim()
            );
            return Err(match ran.code {
                // Couldn't find or reach the server, or it has no such file.
                Some(5..=7 | 22 | 35 | 60) => Error::Offline,
                // Couldn't write the file.
                Some(23) => Error::NoRoom,
                _ => Error::Cut,
            });
        }
        progress(offer.size);
        check_size(to, offer.size)
    }

    /// How curl is asked for `address`. No settings file of the user's (`-q`, which must come
    /// first), nothing but https even after a redirect, no more than `max` bytes. The request
    /// carries the app's name and nothing else.
    fn curl_args(&self, address: &str, max: u64, limit: Duration) -> Vec<String> {
        let only = if self.releases.starts_with("https:") {
            "=https"
        } else {
            "=http"
        };
        [
            "-q",
            "--silent",
            "--show-error",
            "--fail",
            "--location",
            "--max-redirs",
            "5",
            "--proto",
            only,
            "--proto-redir",
            only,
            "--user-agent",
            "mindmirror",
            "--connect-timeout",
            "20",
            "--max-time",
            &limit.as_secs().to_string(),
            "--max-filesize",
            &max.to_string(),
            "--url",
            address,
        ]
        .map(String::from)
        .to_vec()
    }
}

/// Whether the file is as long as the release says.
pub(crate) fn check_size(image: &Path, size: u64) -> Result<(), Error> {
    match std::fs::metadata(image) {
        Ok(m) if m.len() == size => Ok(()),
        _ => Err(Error::Cut),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_is_read_from_three_facts() {
        let read = Published::read(r#"{"version":"0.1.2","min_macos":"13.0","size":5,"new":true}"#);
        let want = Published {
            version: Version([0, 1, 2]),
            min_macos: "13.0".into(),
            size: 5,
        };
        assert_eq!(read, Ok(want));
    }

    #[test]
    fn anything_odd_in_the_facts_is_refused() {
        for bad in [
            "",
            "<html>",
            "[]",
            r#"{"version":"0.1.2"}"#,
            r#"{"version":"../../evil","min_macos":"13.0","size":5}"#,
            r#"{"version":"0.1.2","min_macos":"soon","size":5}"#,
            r#"{"version":"0.1.2","min_macos":"13.0","size":0}"#,
            r#"{"version":"0.1.2","min_macos":"13.0","size":-1}"#,
            r#"{"version":"0.1.2","min_macos":"13.0","size":99999999999999}"#,
        ] {
            let read = Published::read(bad);
            assert!(matches!(read, Err(Error::Unreadable(_))), "{bad}: {read:?}");
        }
    }

    #[test]
    #[cfg(not(feature = "try-updates"))]
    fn updates_come_over_https_from_the_public_releases() {
        let s = Source::releases();
        assert_eq!(
            s.releases,
            "https://github.com/rajparekhinc/mindmirror-app/releases"
        );
        let args = s.curl_args("https://x", 1, Duration::from_secs(1));
        assert_eq!(args[0], "-q", "a .curlrc is read unless -q comes first");
        let after = |flag: &str| {
            let at = args.iter().position(|a| a == flag).unwrap();
            args[at + 1].as_str()
        };
        assert_eq!(after("--proto"), "=https");
        assert_eq!(after("--proto-redir"), "=https");
        assert_eq!(after("--user-agent"), "mindmirror");
    }
}
