//! Whether a download is really mindmirror.
//!
//! Apple's own tools decide, on the files themselves: `codesign` that they're signed with
//! mindmirror's Developer ID and unchanged since, and that Apple notarized them, and `spctl` that
//! this Mac would open them. Only then is anything read from the app: which version it is, and
//! whether this Mac can run it.

use std::io::Read;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use crate::{BUNDLE_ID, Error, GO_ON, TEAM, Updater, Version, place};

/// Apple silicon, as a Mach-O file writes it (`CPU_TYPE_ARM64`).
pub(crate) const ARM64: u32 = 0x0100_000c;
const X86_64: u32 = 0x0100_0007;

/// The processor this app was built for.
pub(crate) fn this_cpu() -> u32 {
    if cfg!(target_arch = "aarch64") {
        ARM64
    } else {
        X86_64
    }
}

/// Signed by Apple's chain with a Developer ID Application certificate of mindmirror's team. The
/// two numbers are Apple's marks for that kind of certificate: one on its issuer, one on itself.
fn by_team() -> String {
    format!(
        "anchor apple generic \
         and certificate 1[field.1.2.840.113635.100.6.2.6] exists \
         and certificate leaf[field.1.2.840.113635.100.6.1.13] exists \
         and certificate leaf[subject.OU] = \"{TEAM}\""
    )
}

/// The disk image is signed by mindmirror's team and unchanged since.
pub(crate) fn check_image(up: &Updater, image: &Path, stop: &AtomicBool) -> Result<(), Error> {
    codesign(up, image, &by_team(), &["--strict"], stop)
}

/// `app` is signed by mindmirror's team, whatever its version.
pub(crate) fn signed_by_team(up: &Updater, app: &Path) -> bool {
    let wanted = format!("identifier \"{BUNDLE_ID}\" and {}", by_team());
    codesign(up, app, &wanted, &[], &GO_ON).is_ok()
}

/// `app` is mindmirror `version` as its team signed it and Apple notarized it, newer than the one
/// running, and this Mac can run it.
pub(crate) fn check_app(
    up: &Updater,
    app: &Path,
    version: Version,
    stop: &AtomicBool,
) -> Result<(), Error> {
    if !place::is_real_folder(app) {
        return Err(Error::NotGenuine("it isn't an app".into()));
    }
    let wanted = format!("identifier \"{BUNDLE_ID}\" and {} and notarized", by_team());
    codesign(up, app, &wanted, &["--strict", "--deep"], stop)?;
    let args = ["--assess".as_ref(), "--type".as_ref(), "execute".as_ref()];
    let opens = up.tools.run(
        &up.tools.spctl,
        args.into_iter().chain([app.as_os_str()]),
        stop,
    )?;
    if !opens.worked {
        return Err(Error::NotGenuine(opens.err.trim().to_owned()));
    }

    let plist = app.join("Contents/Info.plist");
    if fact(up, &plist, "CFBundleIdentifier")? != BUNDLE_ID {
        return Err(Error::NotGenuine("it's another app".into()));
    }
    let is = fact(up, &plist, "CFBundleShortVersionString")?;
    if Version::parse(&is) != Some(version) {
        return Err(Error::NotGenuine(format!("it's {is}, not {version}")));
    }
    if version <= up.running {
        return Err(Error::NotGenuine(format!(
            "{version} isn't newer than {}",
            up.running
        )));
    }
    let macos = fact(up, &plist, "LSMinimumSystemVersion")?;
    if !up.macos_is_at_least(&macos)? {
        return Err(Error::WontRun(format!("it needs macOS {macos}")));
    }
    let program = fact(up, &plist, "CFBundleExecutable")?;
    if program.is_empty() || program.contains('/') {
        return Err(Error::NotGenuine("its program has an odd name".into()));
    }
    let program = app.join("Contents/MacOS").join(program);
    if !built_for(&program, up.cpu) {
        return Err(Error::WontRun("it's for another processor".into()));
    }
    Ok(())
}

fn codesign(
    up: &Updater,
    path: &Path,
    wanted: &str,
    how: &[&str],
    stop: &AtomicBool,
) -> Result<(), Error> {
    let wanted = format!("-R={wanted}");
    let args = ["--verify"].into_iter().chain(how.iter().copied());
    let args = args.chain([wanted.as_str()]).map(std::ffi::OsStr::new);
    let ran = up
        .tools
        .run(&up.tools.codesign, args.chain([path.as_os_str()]), stop)?;
    if ran.worked {
        Ok(())
    } else {
        Err(Error::NotGenuine(ran.err.trim().to_owned()))
    }
}

/// One value from the app's `Info.plist`.
fn fact(up: &Updater, plist: &Path, key: &str) -> Result<String, Error> {
    let args = ["-extract", key, "raw", "-o", "-"].map(std::ffi::OsStr::new);
    let ran = up.tools.run(
        &up.tools.plutil,
        args.into_iter().chain([plist.as_os_str()]),
        &GO_ON,
    )?;
    if !ran.worked {
        return Err(Error::NotGenuine(format!("it has no {key}")));
    }
    Ok(ran.out.trim_end_matches('\n').to_owned())
}

/// Whether the Mach-O file at `program` has code for `cpu`: one processor's file, or one that
/// holds several.
fn built_for(program: &Path, cpu: u32) -> bool {
    let mut head = Vec::new();
    let read = std::fs::File::open(program).and_then(|f| f.take(4096).read_to_end(&mut head));
    if read.is_err() {
        return false;
    }
    let word = |at: usize| {
        let b = head.get(at..at + 4)?;
        Some([b[0], b[1], b[2], b[3]])
    };
    match word(0) {
        Some([0xcf, 0xfa, 0xed, 0xfe]) => word(4).map(u32::from_le_bytes) == Some(cpu),
        Some([0xca, 0xfe, 0xba, 0xbe]) => {
            let many = word(4).map_or(0, u32::from_be_bytes).min(16) as usize;
            (0..many).any(|i| word(8 + i * 20).map(u32::from_be_bytes) == Some(cpu))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_programs_processor_is_read_from_its_first_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("program");
        let is_arm = |bytes: &[u8]| {
            std::fs::write(&file, bytes).unwrap();
            built_for(&file, ARM64)
        };
        let thin = |cpu: u32| [&[0xcf, 0xfa, 0xed, 0xfe][..], &cpu.to_le_bytes()].concat();
        assert!(is_arm(&thin(ARM64)));
        assert!(!is_arm(&thin(X86_64)));
        let both = |cpus: &[u32]| {
            let mut out = vec![0xca, 0xfe, 0xba, 0xbe];
            out.extend((cpus.len() as u32).to_be_bytes());
            for c in cpus {
                out.extend(c.to_be_bytes());
                out.extend([0; 16]);
            }
            out
        };
        assert!(is_arm(&both(&[X86_64, ARM64])));
        assert!(!is_arm(&both(&[X86_64])));
        assert!(!is_arm(b""));
        assert!(!is_arm(b"#!/bin/sh\n"));
        assert!(!is_arm(&[0xca, 0xfe, 0xba, 0xbe, 0xff, 0xff, 0xff, 0xff]));
        assert!(!built_for(&dir.path().join("nothing"), ARM64));
    }
}
