//! Daimo's plugins of Obsidian and of Cursor (or VS Code) follow Daimo's updates by themselves (the author's request,
//! 2026-12-03: no more pressing «update» by hand). The browser's extension has its own path (extension.rs).
//!
//! 1. At the first look of a run, the code shipped with Daimo is copied, file by file where it differs, into every place
//!    the plugin was installed before: each vault Obsidian lists with the plugin in it, each extensions folder of
//!    Cursor and VS Code with the extension in it. A place without the plugin is left alone.
//! 2. When anything changed and the program runs, the plugin is asked to load itself again: a file in the state folder
//!    names the version (`<name>-reload.json`), the plugin watches it and reloads when the version is not its own.
//!    An Obsidian window too old to watch that file (its window report names no version) is sent
//!    `obsidian://tutor-reload`, which it already takes.
//! 3. Each window reports the version it runs (`window-<name>-<pid>.json`). All of them on the version shipped within
//!    `plugin_reload_wait_s` is an update proven, anything else goes to the journal as a failure.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// One of Daimo's plugins of a program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kind {
    /// its name in the state files and the journal, and its folder in voice\plugins of a release
    pub name: &'static str,
    /// the program, as its window reports name it
    pub app: &'static str,
    /// the file of its own that names its version
    pub manifest: &'static str,
    /// its folder in the repository
    pub dev: &'static str,
}

pub const OBSIDIAN: Kind = Kind { name: "obsidian", app: "Obsidian", manifest: "manifest.json", dev: "obsidian-plugin" };
pub const CURSOR: Kind = Kind { name: "cursor", app: "Cursor", manifest: "package.json", dev: "cursor-extension" };
pub const ALL: [Kind; 2] = [OBSIDIAN, CURSOR];

/// A file of a plugin's code, the one rule dist ships by: scripts but not their tests, the manifests, the styles.
pub fn is_code(name: &str) -> bool {
    (name.ends_with(".js") && !name.ends_with(".test.js")) || matches!(name, "manifest.json" | "package.json" | "styles.css")
}

/// The code of `kind` shipped with this Daimo: voice\plugins\<name> of a release, the repository's folder otherwise.
pub fn shipped(voice_dir: &Path, kind: Kind) -> PathBuf {
    crate::config::first_there(voice_dir.join("plugins").join(kind.name), voice_dir.join("..").join(kind.dev))
}

/// The version the plugin in `folder` names.
pub fn version(folder: &Path, kind: Kind) -> Option<String> {
    let v: Value = serde_json::from_slice(&std::fs::read(folder.join(kind.manifest)).ok()?).ok()?;
    v["version"].as_str().map(String::from)
}

/// The folders the Obsidian plugin is installed in: in each vault of obsidian.json (`json`) that has it.
pub fn obsidian_folders(json: Option<&str>) -> Vec<PathBuf> {
    let Some(v) = json.and_then(|t| serde_json::from_str::<Value>(t).ok()) else { return Vec::new() };
    v["vaults"].as_object().into_iter().flatten()
        .filter_map(|(_, vault)| vault["path"].as_str())
        .map(|p| Path::new(p).join(".obsidian").join("plugins").join(crate::plugins::OBSIDIAN_ID))
        .filter(|dir| dir.join(OBSIDIAN.manifest).is_file())
        .collect()
}

/// The folders the extension is installed in, under the extensions of Cursor and VS Code in `home`.
pub fn cursor_folders(home: &Path) -> Vec<PathBuf> {
    [".cursor", ".vscode"].iter()
        .filter_map(|editor| std::fs::read_dir(home.join(editor).join("extensions")).ok())
        .flat_map(|rd| rd.flatten())
        .filter(|e| e.file_name().to_string_lossy().starts_with(crate::plugins::EXTENSION_PREFIX))
        .map(|e| e.path())
        .filter(|dir| dir.join(CURSOR.manifest).is_file())
        .collect()
}

/// Copies the code of `shipped` into `folder`, file by file where it differs; the folder's other files stay. True when
/// anything changed.
pub fn sync(shipped: &Path, folder: &Path) -> Result<bool, String> {
    let mut changed = false;
    for e in std::fs::read_dir(shipped).map_err(|e| format!("{}: {e}", shipped.display()))?.flatten() {
        let from = e.path();
        if !from.is_file() || !is_code(&e.file_name().to_string_lossy()) {
            continue;
        }
        let to = folder.join(e.file_name());
        let new = std::fs::read(&from).map_err(|e| format!("{}: {e}", from.display()))?;
        if std::fs::read(&to).ok().as_deref() != Some(new.as_slice()) {
            std::fs::write(&to, new).map_err(|e| format!("{}: {e}", to.display()))?;
            changed = true;
        }
    }
    Ok(changed)
}

/// One place the code changed in, with the versions before and after.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Updated {
    pub folder: PathBuf,
    pub from: Option<String>,
    pub to: Option<String>,
}

/// The shipped code into each of `folders`; the places that changed, and the ones that failed with why.
pub fn update(kind: Kind, shipped: &Path, folders: &[PathBuf]) -> Vec<Result<Updated, String>> {
    folders.iter().filter_map(|folder| {
        let from = version(folder, kind);
        match sync(shipped, folder) {
            Ok(false) => None,
            Ok(true) => Some(Ok(Updated { folder: folder.clone(), from, to: version(folder, kind) })),
            Err(why) => Some(Err(format!("{}: {why}", folder.display()))),
        }
    }).collect()
}

/// The file the running plugin of `kind` watches for a version to load.
pub fn reload_file(state: &Path, kind: Kind) -> PathBuf {
    state.join(format!("{}-reload.json", kind.name))
}

/// Asks the running plugin of `kind` to load `version` from its folder.
pub fn ask_reload(state: &Path, kind: Kind, version: &str) {
    let _ = std::fs::create_dir_all(state);
    let _ = std::fs::write(reload_file(state, kind), json!({"version": version}).to_string());
}

/// The window reports of `kind` written within `fresh` (a closed program's report is gone or old).
pub fn windows(state: &Path, kind: Kind, fresh: Duration) -> Vec<Value> {
    let prefix = format!("window-{}-", kind.name);
    let Ok(entries) = std::fs::read_dir(state) else { return Vec::new() };
    entries.flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(&prefix) && e.file_name().to_string_lossy().ends_with(".json"))
        .filter(|e| e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|age| age < fresh))
        .filter_map(|e| serde_json::from_slice::<Value>(&std::fs::read(e.path()).ok()?).ok())
        .filter(|v| v["app"] == kind.app)
        .collect()
}

/// The vaults whose Obsidian window runs a plugin too old to name its version, so too old to watch the reload file.
pub fn too_old_to_watch(windows: &[Value]) -> Vec<String> {
    windows.iter()
        .filter(|w| w["version"].as_str().is_none())
        .filter_map(|w| w["projects"][0].as_str())
        .filter_map(|p| Path::new(p).file_name().map(|n| n.to_string_lossy().to_string()))
        .collect()
}

/// The wait for the windows of a plugin to run the version shipped.
#[derive(Debug, Clone, PartialEq)]
pub struct Wait {
    pub kind: Kind,
    pub version: String,
    pub started: Instant,
    pub limit: Duration,
}

/// What one look at the wait found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Look {
    Waiting,
    /// every window runs the version shipped
    Proven,
    /// the limit passed: the versions the windows run
    Failed(Vec<String>),
}

impl Wait {
    pub fn look(&self, windows: &[Value]) -> Look {
        let behind: Vec<String> = windows.iter()
            .map(|w| w["version"].as_str().unwrap_or("none").to_string())
            .filter(|v| *v != self.version)
            .collect();
        match (behind.is_empty(), self.started.elapsed() >= self.limit) {
            (true, _) => Look::Proven,
            (false, false) => Look::Waiting,
            (false, true) => Look::Failed(behind),
        }
    }
}

/// The reload URI of an Obsidian window too old to watch the reload file.
pub fn reload_uri(vault: &str) -> String {
    format!("obsidian://tutor-reload?vault={}", urlencoding::encode(vault))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plugin(dir: &Path, version: &str, code: &str) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("manifest.json"), json!({"id": crate::plugins::OBSIDIAN_ID, "version": version}).to_string()).unwrap();
        std::fs::write(dir.join("main.js"), code).unwrap();
    }

    fn obsidian_json(vaults: &[&Path]) -> String {
        let mut v = json!({"vaults": {}});
        for (i, p) in vaults.iter().enumerate() {
            v["vaults"][format!("{i:016x}")] = json!({"path": p.display().to_string(), "ts": 1});
        }
        v.to_string()
    }

    /// The author's vault and the demo folder both had the plugin 0.0.14 while Daimo shipped a newer one (2026-12-03):
    /// every vault with the plugin gets the new code, and the plugin's tests do not travel into a vault.
    #[test]
    fn every_vault_with_the_plugin_gets_the_new_code_and_not_the_tests() {
        let d = tempfile::tempdir().unwrap();
        let shipped = d.path().join("obsidian-plugin");
        plugin(&shipped, "0.0.15", "new");
        std::fs::write(shipped.join("pointer.js"), "helper").unwrap();
        std::fs::write(shipped.join("pointer.test.js"), "test").unwrap();
        let (a, b) = (d.path().join("Inner Firmament"), d.path().join("Daimo Demo"));
        for v in [&a, &b] {
            plugin(&v.join(".obsidian/plugins").join(crate::plugins::OBSIDIAN_ID), "0.0.14", "old");
        }
        let folders = obsidian_folders(Some(&obsidian_json(&[&a, &b])));
        assert_eq!(folders.len(), 2, "both vaults: {folders:?}");
        let done = update(OBSIDIAN, &shipped, &folders);
        assert_eq!(done.len(), 2, "{done:?}");
        for (r, v) in done.iter().zip([&a, &b]) {
            let r = r.as_ref().unwrap();
            assert_eq!((r.from.as_deref(), r.to.as_deref()), (Some("0.0.14"), Some("0.0.15")));
            let dir = v.join(".obsidian/plugins").join(crate::plugins::OBSIDIAN_ID);
            assert_eq!(std::fs::read_to_string(dir.join("main.js")).unwrap(), "new");
            assert_eq!(std::fs::read_to_string(dir.join("pointer.js")).unwrap(), "helper");
            assert!(!dir.join("pointer.test.js").exists(), "no tests in a vault");
        }
    }

    /// Daimo installs a plugin only on the person's yes: a vault Obsidian lists without the plugin stays as it is.
    #[test]
    fn a_vault_without_the_plugin_is_left_alone() {
        let d = tempfile::tempdir().unwrap();
        let bare = d.path().join("Notes");
        std::fs::create_dir_all(bare.join(".obsidian")).unwrap();
        let with = d.path().join("Vault");
        plugin(&with.join(".obsidian/plugins").join(crate::plugins::OBSIDIAN_ID), "0.0.14", "old");
        let folders = obsidian_folders(Some(&obsidian_json(&[&bare, &with])));
        assert_eq!(folders, vec![with.join(".obsidian").join("plugins").join(crate::plugins::OBSIDIAN_ID)]);
        assert!(obsidian_folders(None).is_empty() && obsidian_folders(Some("not json")).is_empty());
    }

    /// The same code twice: nothing is reported changed the second time, so no reload is asked at each start.
    #[test]
    fn code_already_there_is_no_update() {
        let d = tempfile::tempdir().unwrap();
        let shipped = d.path().join("shipped");
        plugin(&shipped, "0.0.15", "new");
        let folder = d.path().join("installed");
        plugin(&folder, "0.0.14", "old");
        assert_eq!(update(OBSIDIAN, &shipped, &[folder.clone()]).len(), 1);
        assert!(update(OBSIDIAN, &shipped, &[folder]).is_empty(), "nothing changed the second time");
    }

    /// The extension sits in ~/.cursor/extensions and ~/.vscode/extensions as local.active-tab-reporter-<version>: both
    /// get the new code, and the files the editor put there itself (.vsixmanifest) stay.
    #[test]
    fn cursor_and_vs_code_get_the_new_code_and_keep_their_own_files() {
        let d = tempfile::tempdir().unwrap();
        let shipped = d.path().join("cursor-extension");
        std::fs::create_dir_all(&shipped).unwrap();
        std::fs::write(shipped.join("package.json"), r#"{"name":"active-tab-reporter","version":"0.0.2"}"#).unwrap();
        std::fs::write(shipped.join("extension.js"), "new").unwrap();
        std::fs::write(shipped.join("context.test.js"), "test").unwrap();
        for editor in [".cursor", ".vscode"] {
            let dir = d.path().join(editor).join("extensions").join("local.active-tab-reporter-0.0.1");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("package.json"), r#"{"name":"active-tab-reporter","version":"0.0.1"}"#).unwrap();
            std::fs::write(dir.join("extension.js"), "old").unwrap();
            std::fs::write(dir.join(".vsixmanifest"), "editor's own").unwrap();
        }
        std::fs::create_dir_all(d.path().join(".cursor/extensions/someone.else-1.0.0")).unwrap();
        let folders = cursor_folders(d.path());
        assert_eq!(folders.len(), 2, "{folders:?}");
        let done = update(CURSOR, &shipped, &folders);
        assert!(done.iter().all(|r| r.as_ref().is_ok_and(|u| u.from.as_deref() == Some("0.0.1") && u.to.as_deref() == Some("0.0.2"))), "{done:?}");
        for f in &folders {
            assert_eq!(std::fs::read_to_string(f.join("extension.js")).unwrap(), "new");
            assert_eq!(std::fs::read_to_string(f.join(".vsixmanifest")).unwrap(), "editor's own");
            assert!(!f.join("context.test.js").exists());
        }
    }

    #[test]
    fn the_code_is_scripts_manifests_and_styles_without_tests() {
        for yes in ["main.js", "pointer.js", "manifest.json", "package.json", "styles.css"] {
            assert!(is_code(yes), "{yes}");
        }
        for no in ["pointer.test.js", "README.md", "data.json", ".vsixmanifest"] {
            assert!(!is_code(no), "{no}");
        }
    }

    /// The running plugin is asked by a file naming the version it should load.
    #[test]
    fn a_reload_names_the_version_to_load() {
        let d = tempfile::tempdir().unwrap();
        ask_reload(d.path(), CURSOR, "0.0.2");
        let v: Value = serde_json::from_slice(&std::fs::read(reload_file(d.path(), CURSOR)).unwrap()).unwrap();
        assert_eq!(v["version"], "0.0.2");
    }

    /// Only the windows of that program and written lately count: a report a closed program left is not a window.
    #[test]
    fn only_fresh_reports_of_that_program_are_its_windows() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("window-obsidian-1.json"), r#"{"app":"Obsidian","projects":["C:/Vault"],"version":"0.0.15"}"#).unwrap();
        std::fs::write(d.path().join("window-cursor-2.json"), r#"{"app":"Cursor","projects":["C:/work"]}"#).unwrap();
        let seen = windows(d.path(), OBSIDIAN, Duration::from_secs(30));
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0]["version"], "0.0.15");
        assert!(windows(d.path(), OBSIDIAN, Duration::ZERO).is_empty(), "too old to be a running window");
    }

    /// Obsidian 0.0.14 reports no version and does not watch the reload file: its vault gets the link it already takes.
    #[test]
    fn a_window_naming_no_version_is_too_old_to_watch() {
        let w = [json!({"app":"Obsidian","projects":["C:/Users/a/Documents/Daimo Demo"]}), json!({"app":"Obsidian","projects":["C:/Notes"],"version":"0.0.15"})];
        assert_eq!(too_old_to_watch(&w), vec!["Daimo Demo".to_string()]);
        assert_eq!(reload_uri("Daimo Demo"), "obsidian://tutor-reload?vault=Daimo%20Demo");
    }

    /// The update is proven when every window runs the version shipped; past the limit the versions seen are the failure.
    #[test]
    fn the_wait_is_proven_by_every_window_on_the_version_shipped() {
        let wait = Wait { kind: OBSIDIAN, version: "0.0.15".into(), started: Instant::now(), limit: Duration::from_secs(60) };
        let new = json!({"version": "0.0.15"});
        let old = json!({"version": "0.0.14"});
        assert_eq!(wait.look(&[new.clone()]), Look::Proven);
        assert_eq!(wait.look(&[new.clone(), old.clone()]), Look::Waiting, "one window still old");
        assert_eq!(wait.look(&[]), Look::Proven, "the program closed: it loads the new code at its next start");
        let late = Wait { limit: Duration::ZERO, ..wait };
        assert_eq!(late.look(&[new, old, json!({})]), Look::Failed(vec!["0.0.14".into(), "none".into()]));
    }
}
