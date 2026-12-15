//! Versions side by side, as Chrome and Discord keep them: each version of Daimo lives in its own folder
//! `Daimo\app-<version>`, a new one is unpacked beside the running one and marked ready last, and the launcher
//! (`daimo-setup --launch`, what Start and logon run) starts the newest ready one and removes the older ones. A version
//! cut by a power failure has no mark and is never started. What is the person's (the models, memory, journals,
//! recordings) lives once in `Daimo\shared`, reached from each version's voice folder by a junction.

use std::path::{Path, PathBuf};

/// The folders of voice\ that hold the person's things, not the program's: shared by all versions.
pub const SHARED: [&str; 6] = ["models", "memory", "sessions", "recordings", "complaints", "draw"];

/// The file written last into a version's folder: without it the version is not complete.
pub const READY: &str = "ready";

/// The numbers of a version, "0.1.10" is (0, 1, 10).
pub fn numbers(v: &str) -> Option<Vec<u64>> {
    v.trim().trim_start_matches('v').split('.').map(|p| p.parse().ok()).collect()
}

/// The folder of a version: app-0.1.7.
pub fn folder_name(version: &str) -> String {
    format!("app-{}", version.trim_start_matches('v'))
}

/// The version of a folder name, if it is a version's folder.
pub fn version_of(name: &str) -> Option<&str> {
    name.strip_prefix("app-").filter(|v| numbers(v).is_some())
}

/// The versions found in `root` (name, complete), newest first.
pub fn found(root: &Path) -> Vec<(String, bool)> {
    let mut v: Vec<(String, bool)> = std::fs::read_dir(root)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().to_string();
                    version_of(&name).map(|ver| (ver.to_string(), e.path().join(READY).is_file()))
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| numbers(&b.0).cmp(&numbers(&a.0)));
    v
}

/// The newest complete version in `root`: the one the launcher starts.
pub fn newest_ready(root: &Path) -> Option<String> {
    found(root).into_iter().find(|(_, ready)| *ready).map(|(v, _)| v)
}

/// Older versions can be removed once the chosen version runs. A newer one may have just been staged.
pub fn to_remove(root: &Path, started: &str) -> Vec<PathBuf> {
    let now = numbers(started);
    found(root)
        .into_iter()
        .filter(|(v, _)| numbers(v) < now)
        .map(|(v, _)| root.join(folder_name(&v)))
        .collect()
}

/// Links each shared folder into a version's voice folder (made where missing, the shared one too).
pub fn link_shared(root: &Path, version_dir: &Path) -> Result<(), String> {
    let voice = version_dir.join("voice");
    std::fs::create_dir_all(&voice).map_err(|e| e.to_string())?;
    for name in SHARED {
        let target = root.join("shared").join(name);
        std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
        let link = voice.join(name);
        if link.exists() {
            continue;
        }
        junction(&link, &target)?;
    }
    Ok(())
}

/// A directory junction: needs no administrator rights, unlike a symbolic link.
fn junction(link: &Path, target: &Path) -> Result<(), String> {
    let mut c = spawn::command("cmd");
    c.arg("/C").arg("mklink").arg("/J").arg(link).arg(target);
    let out = c.output().map_err(|e| e.to_string())?;
    if out.status.success() && link.is_dir() {
        Ok(())
    } else {
        Err(format!("junction {} -> {}: {}", link.display(), target.display(), String::from_utf8_lossy(&out.stderr).trim()))
    }
}

/// Unpacks the zip of a release (its files under Daimo\) into the folder of `version` beside the running one: a
/// folder left by a cut unpacking is cleared first, the shared folders are linked before the files come, so what the
/// zip has in models\ lands in shared\. Not ready until [`mark_ready`].
pub fn unpack(root: &Path, zip: &Path, version: &str) -> Result<PathBuf, String> {
    let version = version_of(&folder_name(version)).filter(|v| v.split('.').count() == 3)
        .map(str::to_owned).ok_or("invalid version folder")?;
    let dir = root.join(folder_name(&version));
    if dir.exists() {
        clear(&dir)?;
    }
    link_shared(root, &dir)?;
    // beside a flat install the models are already here, in use by the running version: hard links put them into
    // shared\ at once (no copy, no second download of gigabytes)
    let flat_models = root.join("voice").join("models");
    if flat_models.is_dir() {
        hard_link_tree(&flat_models, &root.join("shared").join("models"))?;
    }
    let tar = Path::new(&std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())).join(r"System32\tar.exe");
    let mut c = spawn::command(tar);
    c.arg("-x").arg("-f").arg(zip).arg("--strip-components=1").arg("-C").arg(&dir);
    let ok = c.status().map_err(|e| e.to_string())?;
    if !ok.success() || !spawn::names::core_in(&dir).is_file() {
        return Err(format!("{} did not unpack into {}", zip.display(), dir.display()));
    }
    Ok(dir)
}

/// Removes a version's folder without following its junctions into shared\ (the person's things stay).
fn clear(dir: &Path) -> Result<(), String> {
    for name in SHARED {
        let link = dir.join("voice").join(name);
        // a junction is removed as an empty directory: remove_dir does not go inside
        if link.exists() && std::fs::symlink_metadata(&link).map(|m| m.file_type().is_symlink() || is_junction(&link)).unwrap_or(false) {
            let _ = std::fs::remove_dir(&link);
        }
    }
    std::fs::remove_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))
}

/// Whether a folder is a junction (a reparse point), which remove_dir_all must not enter.
fn is_junction(p: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        std::fs::symlink_metadata(p).map(|m| m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0).unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        let _ = p;
        false
    }
}

/// Marks a version complete: written last, after its files and its models.
pub fn mark_ready(dir: &Path) -> Result<(), String> {
    std::fs::write(dir.join(READY), "").map_err(|e| e.to_string())
}

/// Removes the given versions' folders; the shared folders stay. Errors are skipped: a version still running is left
/// for the next start.
pub fn remove(dirs: &[PathBuf]) {
    for d in dirs {
        let _ = clear(d);
    }
}

/// The program folder of the first versions (bin\ and voice\ right in Daimo\): the person's folders move into shared\
/// (done by the launcher, while no Daimo runs), and the old program files go.
pub fn migrate_flat(root: &Path) -> Result<bool, String> {
    let voice = root.join("voice");
    if !spawn::names::core_in(root).is_file() {
        return Ok(false);
    }
    for name in SHARED {
        let from = voice.join(name);
        if from.is_dir() {
            merge_into(&from, &root.join("shared").join(name))?;
        }
    }
    let _ = std::fs::remove_dir_all(root.join("bin"));
    let _ = std::fs::remove_dir_all(&voice);
    let _ = std::fs::remove_file(root.join("level.txt"));
    Ok(true)
}

/// Hard links every file of `from` into `to`, keeping what `to` already holds: the same bytes under two names.
fn hard_link_tree(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for e in std::fs::read_dir(from).map_err(|e| e.to_string())?.flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if src.is_dir() {
            hard_link_tree(&src, &dst)?;
        } else if !dst.exists() {
            std::fs::hard_link(&src, &dst).map_err(|e| format!("{}: {e}", src.display()))?;
        }
    }
    Ok(())
}

/// Moves what is in `from` into `to` (renames, no copy: the models are gigabytes), keeping what `to` already holds.
fn merge_into(from: &Path, to: &Path) -> Result<(), String> {
    if !to.exists() {
        std::fs::create_dir_all(to.parent().unwrap_or(to)).map_err(|e| e.to_string())?;
        return std::fs::rename(from, to).map_err(|e| format!("{}: {e}", from.display()));
    }
    for e in std::fs::read_dir(from).map_err(|e| e.to_string())?.flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if src.is_dir() {
            merge_into(&src, &dst)?;
        } else if !dst.exists() {
            std::fs::rename(&src, &dst).map_err(|e| format!("{}: {e}", src.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(root: &Path, v: &str, ready: bool) {
        let d = root.join(folder_name(v));
        std::fs::create_dir_all(d.join("bin")).unwrap();
        if ready {
            std::fs::write(d.join(READY), "").unwrap();
        }
    }


    fn zip_of(dir: &Path, files: &[(&str, &str)]) -> PathBuf {
        let src = dir.join("src");
        for (p, text) in files {
            let f = src.join("Daimo").join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, text).unwrap();
        }
        let zip = dir.join("tutor.zip");
        let tar = Path::new(&std::env::var("SystemRoot").unwrap()).join(r"System32\tar.exe");
        assert!(spawn::command(tar).args(["-a", "-c", "-f"]).arg(&zip).arg("-C").arg(&src).arg("Daimo").status().unwrap().success());
        zip
    }

    #[test]
    fn a_new_version_is_unpacked_beside_the_running_one_and_marked_ready_last() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("Daimo");
        let zip = zip_of(d.path(), &[("bin/daimo-core.exe", "new"), ("voice/models/silero_vad.onnx", "vad"), ("voice/catalog.json", "{\"base_url\":\"x\",\"files\":[]}"), ("level.txt", "x86-64-v3")]);
        version(&root, "0.1.6", true);
        let dir = unpack(&root, &zip, "0.1.7").unwrap();
        assert_eq!(dir, root.join("app-0.1.7"));
        assert_eq!(std::fs::read_to_string(spawn::names::core_in(&dir)).unwrap(), "new");
        assert!(root.join("shared/models/silero_vad.onnx").is_file(), "what the zip has in models lands in the shared folder");
        assert!(!dir.join(READY).exists(), "not ready before its models are in");
        mark_ready(&dir).unwrap();
        assert_eq!(newest_ready(&root).as_deref(), Some("0.1.7"));
        assert!(root.join("app-0.1.6/bin").is_dir(), "the running version is untouched");
    }

    #[test]
    fn a_new_version_beside_a_flat_install_reuses_its_models_without_fetching_them_again() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("Daimo");
        std::fs::create_dir_all(root.join("voice/models/whisper")).unwrap();
        std::fs::write(root.join("voice/models/whisper/big.bin"), "3 GB").unwrap();
        let zip = zip_of(d.path(), &[("bin/daimo-core.exe", "new"), ("voice/catalog.json", "{}")]);
        unpack(&root, &zip, "0.1.9").unwrap();
        assert_eq!(std::fs::read_to_string(root.join("shared/models/whisper/big.bin")).unwrap(), "3 GB", "linked, not fetched");
        assert!(root.join("voice/models/whisper/big.bin").is_file(), "the running flat version keeps its file");
    }

    #[test]
    fn a_cut_unpacking_is_started_over() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("Daimo");
        let zip = zip_of(d.path(), &[("bin/daimo-core.exe", "new"), ("voice/catalog.json", "{}")]);
        std::fs::create_dir_all(root.join("app-0.1.7/bin")).unwrap();
        std::fs::write(root.join("app-0.1.7/bin/half.dll"), "cut").unwrap();
        let dir = unpack(&root, &zip, "0.1.7").unwrap();
        assert!(!dir.join("bin/half.dll").exists(), "the cut folder is cleared first");
    }

    #[test]
    fn the_newest_complete_version_starts_and_a_cut_one_never() {
        let d = tempfile::tempdir().unwrap();
        version(d.path(), "0.1.9", true);
        version(d.path(), "0.1.10", true);
        version(d.path(), "0.1.11", false); // the computer went off while it was unpacked
        std::fs::create_dir_all(d.path().join("shared")).unwrap();
        assert_eq!(newest_ready(d.path()).as_deref(), Some("0.1.10"), "10 after 9, by numbers; 11 is not complete");
        assert_eq!(found(d.path()).len(), 3, "shared and other folders are not versions");
    }

    #[test]
    fn the_older_versions_go_once_the_new_one_runs_and_an_update_under_way_stays() {
        let d = tempfile::tempdir().unwrap();
        version(d.path(), "0.1.8", false);
        version(d.path(), "0.1.9", true);
        version(d.path(), "0.1.10", true);
        version(d.path(), "0.1.11", false);
        version(d.path(), "0.1.12", true); // completed just after the launcher chose 0.1.10
        let gone: Vec<String> = to_remove(d.path(), "0.1.10").iter().map(|p| p.file_name().unwrap().to_string_lossy().to_string()).collect();
        assert_eq!(gone, ["app-0.1.9", "app-0.1.8"], "the older ones, complete or cut; 0.1.11 may be the update being unpacked");
    }

    #[test]
    fn a_version_reaches_the_shared_folders_of_the_person() {
        let d = tempfile::tempdir().unwrap();
        let v = d.path().join(folder_name("0.1.7"));
        link_shared(d.path(), &v).unwrap();
        std::fs::write(v.join("voice").join("memory").join("note.md"), "kept").unwrap();
        assert_eq!(std::fs::read_to_string(d.path().join("shared").join("memory").join("note.md")).unwrap(), "kept");
        let w = d.path().join(folder_name("0.1.8"));
        link_shared(d.path(), &w).unwrap();
        assert_eq!(std::fs::read_to_string(w.join("voice").join("memory").join("note.md")).unwrap(), "kept", "the next version sees it");
        remove(&[v.clone()]);
        assert!(!v.exists());
        assert!(d.path().join("shared").join("memory").join("note.md").is_file(), "removing a version keeps what is shared");
    }

    #[test]
    fn the_first_flat_install_moves_its_folders_into_shared_and_drops_its_program() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("bin")).unwrap();
        // the first installs were made when the program was still named after the product's first name
        std::fs::write(d.path().join("bin").join("tutor-core.exe"), "").unwrap();
        std::fs::create_dir_all(d.path().join("voice").join("models").join("silero")).unwrap();
        std::fs::write(d.path().join("voice").join("models").join("silero").join("a.bin"), "model").unwrap();
        std::fs::create_dir_all(d.path().join("voice").join("prompts")).unwrap();
        // the new version was unpacked first: sharedmodels already holds what its zip had
        std::fs::create_dir_all(d.path().join("shared").join("models")).unwrap();
        std::fs::write(d.path().join("shared").join("models").join("vad.onnx"), "new").unwrap();
        assert!(migrate_flat(d.path()).unwrap());
        assert!(d.path().join("shared").join("models").join("vad.onnx").is_file(), "what is there stays");
        assert!(d.path().join("shared").join("models").join("silero").join("a.bin").is_file(), "3 GB of models are moved, not fetched again");
        assert!(!d.path().join("bin").exists() && !d.path().join("voice").exists());
        assert!(!migrate_flat(d.path()).unwrap(), "once only");
    }
}
