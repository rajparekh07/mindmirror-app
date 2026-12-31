//! The licences of everything the app ships with, and the app menu's Licences item that opens them.
//!
//! They're one text file, `assets/Licences.txt`, which `scripts/bundle-mac.sh` puts in the app's
//! Resources folder. A test writes it from `Cargo.lock` and fails when it's out of date (see
//! `licences_tests`).

use std::path::{Path, PathBuf};

use rune::Tx;

use crate::State;

const FILE: &str = "Licences.txt";

/// The app menu's Licences item, right under About.
pub(crate) fn app_menu() -> rune::MenuItem<State> {
    rune::MenuItem::new("Licences", open).id("licences")
}

pub(crate) fn open(_: &mut State, tx: &mut Tx) {
    let file = std::env::current_exe().ok().and_then(|exe| file(&exe));
    let opened = file.is_some_and(|file| tx.open_path(file).is_ok());
    if !opened {
        eprintln!("mindmirror: can't open {FILE}");
    }
}

/// The file for the app at `exe`: in the bundle's Resources on a Mac, in `share/mindmirror` beside
/// `bin` on Linux, or in the repo when it was started from the build folder.
fn file(exe: &Path) -> Option<PathBuf> {
    let app = exe.parent()?.parent()?;
    let bundled = app.join("Resources").join(FILE);
    let installed = app.join("share/mindmirror").join(FILE);
    let in_repo = exe
        .ancestors()
        .map(|dir| dir.join("crates/mm-app/assets").join(FILE));
    [bundled, installed]
        .into_iter()
        .chain(in_repo)
        .find(|path| path.is_file())
}

#[cfg(test)]
#[path = "licences_tests.rs"]
mod tests;
