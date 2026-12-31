//! mm-icloud: mindmirror and iCloud Drive.
//!
//! mindmirror syncs notes the simplest way that works for an app outside the App Store: the notes
//! folder lives in iCloud Drive, in `iCloud Drive/mindmirror`. macOS then uploads every save and
//! downloads what other Macs save, with no iCloud entitlement, provisioning profile or CloudKit
//! container. This crate answers the questions around that:
//!
//! - [`status`]: can this Mac sync? Signed in to an Apple Account, with iCloud Drive on, and
//!   where iCloud Drive's folder is ([`Status`]).
//! - [`notes_folder`], [`in_drive`], [`shown`]: the notes folder in iCloud Drive, and showing a
//!   path in it the way the Finder does.
//! - [`open_settings`]: an app can't sign anyone in to iCloud, so it opens System Settings at the
//!   Apple Account page instead.
//! - [`download`]: asks macOS to download everything in a folder that's only in iCloud so far
//!   (with "Optimize Mac Storage" on, macOS leaves `.<name>.icloud` placeholders).
//!
//! No UI code and no mindmirror crates here.

use std::io;
use std::path::{Path, PathBuf};

/// The folder in iCloud Drive that holds the notes.
pub const FOLDER_NAME: &str = "mindmirror";

/// System Settings' Apple Account page (macOS 13 and later), where people sign in to iCloud and
/// turn iCloud Drive on.
pub const SETTINGS_URL: &str =
    "x-apple.systempreferences:com.apple.systempreferences.AppleIDSettings";

/// Whether this Mac can keep notes in iCloud Drive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// Not a Mac: there's no iCloud Drive to sync with.
    Unsupported,
    /// No Apple Account is signed in on this Mac.
    SignedOut,
    /// Signed in, but iCloud Drive is off (or its folder isn't on this Mac).
    DriveOff,
    /// iCloud Drive is on. Its folder on this Mac.
    Ready(PathBuf),
}

/// iCloud Drive's folder for a home folder: `~/Library/Mobile Documents/com~apple~CloudDocs`.
/// The Finder shows it as "iCloud Drive".
pub fn drive_folder(home: &Path) -> PathBuf {
    home.join("Library")
        .join("Mobile Documents")
        .join("com~apple~CloudDocs")
}

/// The notes folder in iCloud Drive: `iCloud Drive/mindmirror`.
pub fn notes_folder(drive: &Path) -> PathBuf {
    drive.join(FOLDER_NAME)
}

/// Whether `path` is in iCloud Drive (for the home folder `home`).
pub fn in_drive(path: &Path, home: &Path) -> bool {
    path.starts_with(drive_folder(home))
}

/// Whether `path` is in iCloud Drive for whichever home folder holds it: under
/// `Library/Mobile Documents`. For code that doesn't know the home folder.
pub fn looks_in_drive(path: &Path) -> bool {
    let parts: Vec<_> = path.components().map(|c| c.as_os_str()).collect();
    parts
        .windows(2)
        .any(|w| w[0] == "Library" && w[1] == "Mobile Documents")
}

/// `path` as the Finder names it when it's in iCloud Drive: `iCloud Drive › mindmirror`.
/// `None` for a path outside iCloud Drive.
pub fn shown(path: &Path, home: &Path) -> Option<String> {
    let rest = path.strip_prefix(drive_folder(home)).ok()?;
    let mut out = String::from("iCloud Drive");
    for part in rest.components() {
        out.push_str(" › ");
        out.push_str(&part.as_os_str().to_string_lossy());
    }
    Some(out)
}

/// This Mac's status, read from macOS's account list and iCloud Drive's folder. Off macOS,
/// [`Status::Unsupported`].
pub fn status() -> Status {
    if !cfg!(target_os = "macos") {
        return Status::Unsupported;
    }
    let Some(home) = home() else {
        return Status::DriveOff;
    };
    let accounts = std::fs::read(accounts_file(&home)).ok();
    status_in(&home, accounts.as_deref())
}

/// [`status`] for a home folder and the bytes of its account list (`None`: not there or not
/// readable), on any platform, for tests.
pub fn status_in(home: &Path, accounts: Option<&[u8]>) -> Status {
    let drive = drive_folder(home);
    let folder = drive.is_dir();
    match accounts.and_then(read_accounts) {
        Some(Accounts {
            signed_in: false, ..
        }) => Status::SignedOut,
        Some(Accounts {
            drive: Some(false), ..
        }) => Status::DriveOff,
        // Signed in (or the list can't be read): iCloud Drive's folder decides.
        _ if folder => Status::Ready(drive),
        _ => Status::DriveOff,
    }
}

/// `~/Library/Preferences/MobileMeAccounts.plist`, where macOS lists the Apple Accounts signed in
/// and the iCloud services each has on.
fn accounts_file(home: &Path) -> PathBuf {
    home.join("Library")
        .join("Preferences")
        .join("MobileMeAccounts.plist")
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// What the account list says.
#[derive(Debug, PartialEq)]
struct Accounts {
    /// An account is signed in.
    signed_in: bool,
    /// Whether that account has iCloud Drive (`MOBILE_DOCUMENTS`) on. `None` when the list
    /// doesn't say.
    drive: Option<bool>,
}

/// Reads the account list: `{ Accounts: [{ AccountID, LoggedIn, Services: [{ Name, Enabled }] }] }`.
/// `None` when it isn't a plist of that shape.
fn read_accounts(bytes: &[u8]) -> Option<Accounts> {
    let value = plist::Value::from_reader(io::Cursor::new(bytes)).ok()?;
    let accounts = value.as_dictionary()?.get("Accounts")?.as_array()?;
    let mut out = Accounts {
        signed_in: false,
        drive: None,
    };
    for account in accounts.iter().filter_map(plist::Value::as_dictionary) {
        let has_id = account
            .get("AccountID")
            .and_then(plist::Value::as_string)
            .is_some_and(|id| !id.is_empty());
        let logged_in = account.get("LoggedIn").and_then(truth).unwrap_or(true);
        if !has_id || !logged_in {
            continue;
        }
        out.signed_in = true;
        let services = account
            .get("Services")
            .and_then(plist::Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default();
        for service in services.iter().filter_map(plist::Value::as_dictionary) {
            if service.get("Name").and_then(plist::Value::as_string) == Some("MOBILE_DOCUMENTS") {
                let on = service.get("Enabled").and_then(truth).unwrap_or(false);
                out.drive = Some(out.drive.unwrap_or(false) || on);
            }
        }
    }
    Some(out)
}

/// A plist yes or no: a boolean, or a number (0 is no).
fn truth(v: &plist::Value) -> Option<bool> {
    match v {
        plist::Value::Boolean(b) => Some(*b),
        plist::Value::Integer(i) => i.as_signed().map(|n| n != 0),
        _ => None,
    }
}

/// Opens System Settings at the Apple Account page.
pub fn open_settings() -> io::Result<()> {
    if !cfg!(target_os = "macos") {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "iCloud settings are only on a Mac",
        ));
    }
    let status = std::process::Command::new("/usr/bin/open")
        .arg(SETTINGS_URL)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("open exited with {status}")))
    }
}

/// Asks macOS to download everything in `folder` that's only in iCloud so far, without waiting
/// for it. Does nothing off macOS.
pub fn download(folder: &Path) -> io::Result<()> {
    if !cfg!(target_os = "macos") {
        return Ok(());
    }
    let mut child = std::process::Command::new("/usr/bin/brctl")
        .arg("download")
        .arg(folder)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    // Reap it when it's done, so it never lingers as a zombie.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn accounts(services: &str, extra: &str) -> Vec<u8> {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>Accounts</key><array><dict>
<key>AccountID</key><string>me@example.com</string>{extra}
<key>Services</key><array>{services}</array>
</dict></array></dict></plist>"#
        )
        .into_bytes()
    }

    fn service(name: &str, on: &str) -> String {
        format!("<dict><key>Name</key><string>{name}</string><key>Enabled</key>{on}</dict>")
    }

    fn home_with_drive() -> tempfile::TempDir {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(drive_folder(home.path())).unwrap();
        home
    }

    #[test]
    fn signed_in_with_drive_on_is_ready() {
        let home = home_with_drive();
        let list = accounts(
            &(service("MOBILE_DOCUMENTS", "<true/>") + &service("MAIL", "<false/>")),
            "<key>LoggedIn</key><true/>",
        );
        assert_eq!(
            status_in(home.path(), Some(&list)),
            Status::Ready(drive_folder(home.path()))
        );
        // A number counts too.
        let list = accounts(&service("MOBILE_DOCUMENTS", "<integer>1</integer>"), "");
        assert!(matches!(
            status_in(home.path(), Some(&list)),
            Status::Ready(_)
        ));
    }

    #[test]
    fn the_binary_list_macos_writes_is_read_too() {
        let home = home_with_drive();
        let xml = accounts(&service("MOBILE_DOCUMENTS", "<false/>"), "");
        let value = plist::Value::from_reader_xml(xml.as_slice()).unwrap();
        let mut binary = Vec::new();
        value.to_writer_binary(&mut binary).unwrap();
        assert!(binary.starts_with(b"bplist"));
        assert_eq!(status_in(home.path(), Some(&binary)), Status::DriveOff);
    }

    #[test]
    fn no_account_is_signed_out() {
        let home = home_with_drive();
        let empty = br#"<?xml version="1.0"?><plist version="1.0"><dict><key>Accounts</key><array/></dict></plist>"#;
        assert_eq!(status_in(home.path(), Some(empty)), Status::SignedOut);
        let logged_out = accounts(
            &service("MOBILE_DOCUMENTS", "<true/>"),
            "<key>LoggedIn</key><false/>",
        );
        assert_eq!(status_in(home.path(), Some(&logged_out)), Status::SignedOut);
    }

    #[test]
    fn drive_off_or_its_folder_missing_is_off() {
        let home = home_with_drive();
        let off = accounts(&service("MOBILE_DOCUMENTS", "<false/>"), "");
        assert_eq!(status_in(home.path(), Some(&off)), Status::DriveOff);
        let bare = tempfile::tempdir().unwrap();
        let on = accounts(&service("MOBILE_DOCUMENTS", "<true/>"), "");
        assert_eq!(status_in(bare.path(), Some(&on)), Status::DriveOff);
    }

    #[test]
    fn an_unreadable_list_goes_by_the_folder() {
        let home = home_with_drive();
        assert!(matches!(status_in(home.path(), None), Status::Ready(_)));
        assert!(matches!(
            status_in(home.path(), Some(b"not a plist")),
            Status::Ready(_)
        ));
        let bare = tempfile::tempdir().unwrap();
        assert_eq!(status_in(bare.path(), None), Status::DriveOff);
        // A list without the service says nothing about iCloud Drive: the folder decides.
        let other = accounts(&service("MAIL", "<true/>"), "");
        assert!(matches!(
            status_in(home.path(), Some(&other)),
            Status::Ready(_)
        ));
    }

    #[test]
    fn paths_in_icloud_drive_are_shown_as_the_finder_names_them() {
        let home = Path::new("/Users/me");
        let notes = notes_folder(&drive_folder(home));
        assert!(in_drive(&notes, home));
        assert_eq!(shown(&notes, home).unwrap(), "iCloud Drive › mindmirror");
        assert_eq!(shown(&drive_folder(home), home).unwrap(), "iCloud Drive");
        assert!(!in_drive(Path::new("/Users/me/mindmirror"), home));
        assert!(looks_in_drive(&notes));
        assert!(!looks_in_drive(Path::new("/Users/me/mindmirror")));
        assert_eq!(shown(Path::new("/Users/me/mindmirror"), home), None);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn off_a_mac_nothing_syncs() {
        assert_eq!(status(), Status::Unsupported);
        assert!(open_settings().is_err());
        assert!(download(Path::new("/nowhere")).is_ok());
    }
}
