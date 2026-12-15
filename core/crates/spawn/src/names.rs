//! The names of Daimo's own files and folders, in one place for the program, its installer and the release. Up to
//! 0.1.45 they were named after the first name of the product (tutor-core.exe, tutor-setup.exe, the folder Tutor): an
//! installation made then keeps its folders, and every reader looks for the new name first and the old one second.

use std::path::{Path, PathBuf};

/// The program itself, in bin\ of a version.
pub const CORE: &str = "daimo-core.exe";
/// The program the browser extension talks to, beside [`CORE`].
pub const HOST: &str = "daimo-browser-host.exe";
/// The installer, kept in the program folder as the launcher and the uninstaller.
pub const LAUNCHER: &str = "daimo-setup.exe";
/// The folder of the program, of its settings and of its data, and the top folder of a release's zip.
pub const FOLDER: &str = "Daimo";

pub const OLD_CORE: &str = "tutor-core.exe";
pub const OLD_LAUNCHER: &str = "tutor-setup.exe";
pub const OLD_FOLDER: &str = "Tutor";

/// The process names of a running Daimo, new and old, as PowerShell's Get-Process takes them.
pub const PROCESSES: &str = "daimo-core,tutor-core";

/// The zip of a release for a build level ("x86-64-v3").
pub fn zip(level: &str) -> String {
    format!("daimo-{level}.zip")
}

/// `new` unless only `old` is there.
fn present(new: PathBuf, old: PathBuf, there: impl Fn(&Path) -> bool) -> PathBuf {
    if !there(&new) && there(&old) {
        old
    } else {
        new
    }
}

/// The program of the version (or of the first, flat installation) in `dir`: bin\daimo-core.exe, or the
/// bin\tutor-core.exe of a version up to 0.1.45 that is still there.
pub fn core_in(dir: &Path) -> PathBuf {
    let bin = dir.join("bin");
    present(bin.join(CORE), bin.join(OLD_CORE), Path::is_file)
}

/// The launcher of the program folder `root`: daimo-setup.exe, or the tutor-setup.exe an older installation has.
pub fn launcher_in(root: &Path) -> PathBuf {
    present(root.join(LAUNCHER), root.join(OLD_LAUNCHER), Path::is_file)
}

/// Daimo's folder inside `parent` (Programs, %APPDATA%, %LOCALAPPDATA%, Documents): Daimo, or the Tutor an older
/// installation made there, so that nothing the person has is left behind.
pub fn folder_in(parent: &Path) -> PathBuf {
    present(parent.join(FOLDER), parent.join(OLD_FOLDER), Path::is_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("daimo-names-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_new_place_gets_the_new_names() {
        let d = scratch("new");
        assert_eq!(core_in(&d), d.join("bin").join("daimo-core.exe"));
        assert_eq!(launcher_in(&d), d.join("daimo-setup.exe"));
        assert_eq!(folder_in(&d), d.join("Daimo"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn what_an_older_installation_left_is_found_under_its_old_name() {
        let d = scratch("old");
        std::fs::create_dir_all(d.join("bin")).unwrap();
        std::fs::write(d.join("bin").join("tutor-core.exe"), "").unwrap();
        std::fs::write(d.join("tutor-setup.exe"), "").unwrap();
        std::fs::create_dir(d.join("Tutor")).unwrap();
        assert_eq!(core_in(&d), d.join("bin").join("tutor-core.exe"));
        assert_eq!(launcher_in(&d), d.join("tutor-setup.exe"));
        assert_eq!(folder_in(&d), d.join("Tutor"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    #[test]
    fn a_release_names_its_zip_by_the_build_level() {
        assert_eq!(zip("x86-64-v3"), "daimo-x86-64-v3.zip");
    }

    fn the_new_name_wins_where_both_are_there() {
        let d = scratch("both");
        std::fs::create_dir_all(d.join("bin")).unwrap();
        for f in ["bin/tutor-core.exe", "bin/daimo-core.exe", "tutor-setup.exe", "daimo-setup.exe"] {
            std::fs::write(d.join(f), "").unwrap();
        }
        std::fs::create_dir(d.join("Tutor")).unwrap();
        std::fs::create_dir(d.join("Daimo")).unwrap();
        assert_eq!(core_in(&d), d.join("bin").join("daimo-core.exe"));
        assert_eq!(launcher_in(&d), d.join("daimo-setup.exe"));
        assert_eq!(folder_in(&d), d.join("Daimo"));
        let _ = std::fs::remove_dir_all(&d);
    }

}
