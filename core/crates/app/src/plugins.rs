//! The plugins Daimo shows and selects with: the extension of Cursor and VS Code, and the plugin of Obsidian. A new
//! computer has neither (the first trial selected nothing, 2026-11-26): «Мастер» asks, and `[[set: plugin = cursor]]`
//! or `[[set: plugin = obsidian]]` installs them from the program folder (voice\plugins, shipped by dist).

use std::path::{Path, PathBuf};

/// The id of the Obsidian plugin, its folder in a vault's .obsidian\plugins.
pub const OBSIDIAN_ID: &str = "tutor-active-tab";
/// The extension of Cursor and VS Code as their folder names it (publisher.name-version).
pub const EXTENSION_PREFIX: &str = "local.active-tab-reporter-";

/// Whether the extension is in the extensions folder of Cursor or VS Code (~/.cursor/extensions, ~/.vscode/extensions).
pub fn extension_installed(home: &Path) -> bool {
    [".cursor", ".vscode"].iter().any(|d| {
        std::fs::read_dir(home.join(d).join("extensions"))
            .map(|rd| rd.flatten().any(|e| e.file_name().to_string_lossy().starts_with(EXTENSION_PREFIX)))
            .unwrap_or(false)
    })
}

/// Whether the vault has the plugin, switched on.
pub fn obsidian_installed(vault: &Path) -> bool {
    let on = std::fs::read_to_string(vault.join(".obsidian").join("community-plugins.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<String>>(&t).ok())
        .is_some_and(|l| l.iter().any(|id| id == OBSIDIAN_ID));
    on && vault.join(".obsidian").join("plugins").join(OBSIDIAN_ID).join("main.js").is_file()
}

/// Makes `vault` an Obsidian vault with the plugin in it and switched on (Obsidian then asks once to trust the vault,
/// which the person confirms), and lists the vault in obsidian.json, so that obsidian:// links find it.
pub fn install_obsidian(source: &Path, vault: &Path, obsidian_json: &Path) -> Result<(), String> {
    let dir = vault.join(".obsidian").join("plugins").join(OBSIDIAN_ID);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    for e in std::fs::read_dir(source).map_err(|e| format!("{}: {e}", source.display()))?.flatten() {
        let p = e.path();
        if p.is_file() {
            std::fs::copy(&p, dir.join(e.file_name())).map_err(|e| e.to_string())?;
        }
    }
    let list = vault.join(".obsidian").join("community-plugins.json");
    let mut ids: Vec<String> = std::fs::read_to_string(&list).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    if !ids.iter().any(|id| id == OBSIDIAN_ID) {
        ids.push(OBSIDIAN_ID.into());
    }
    std::fs::write(&list, serde_json::to_string_pretty(&ids).unwrap()).map_err(|e| e.to_string())?;
    let known = std::fs::read_to_string(obsidian_json).ok();
    if let Some(dir) = obsidian_json.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(obsidian_json, with_vault(known.as_deref(), vault)).map_err(|e| e.to_string())
}

/// Takes the plugin out of `vault`: its folder and its id in the list of plugins switched on; the rest stays.
pub fn remove_obsidian(vault: &Path) -> Result<(), String> {
    let dir = vault.join(".obsidian").join("plugins").join(OBSIDIAN_ID);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    }
    let list = vault.join(".obsidian").join("community-plugins.json");
    if let Some(mut ids) = std::fs::read_to_string(&list).ok().and_then(|t| serde_json::from_str::<Vec<String>>(&t).ok()) {
        ids.retain(|id| id != OBSIDIAN_ID);
        std::fs::write(&list, serde_json::to_string_pretty(&ids).unwrap()).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Takes the extension out of Cursor, else VS Code, by their own command (`--uninstall-extension`).
pub fn remove_extension(cli: &Path) -> Result<(), String> {
    let mut c = spawn::command(cli);
    c.arg("--uninstall-extension").arg(EXTENSION_PREFIX.trim_end_matches('-'));
    let out = c.output().map_err(|e| format!("{}: {e}", cli.display()))?;
    if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
}

/// obsidian.json with `vault` among its vaults (kept as it is when already there).
pub fn with_vault(json: Option<&str>, vault: &Path) -> String {
    let mut v: serde_json::Value = json.and_then(|t| serde_json::from_str(t).ok()).unwrap_or_else(|| serde_json::json!({}));
    if !v["vaults"].is_object() {
        v["vaults"] = serde_json::json!({});
    }
    let path = vault.display().to_string();
    let there = v["vaults"].as_object().unwrap().values().any(|x| x["path"].as_str().is_some_and(|p| Path::new(p) == vault));
    if !there {
        // an id of 16 hex digits, as Obsidian makes them
        let id = format!("{:016x}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1));
        let ts = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
        v["vaults"][id] = serde_json::json!({"path": path, "ts": ts});
    }
    serde_json::to_string(&v).unwrap()
}

/// Installs the extension into Cursor, else VS Code, by their own command (`--install-extension`).
pub fn install_extension(vsix: &Path, cli: &Path) -> Result<(), String> {
    let mut c = spawn::command(cli);
    c.arg("--install-extension").arg(vsix).arg("--force");
    let out = c.output().map_err(|e| format!("{}: {e}", cli.display()))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// The vault the Obsidian plugin goes into: the workspace when it is a folder, else the vault Obsidian has open, else
/// the one it opened last (obsidian.json, `json`).
pub fn obsidian_target(workspace: &str, json: Option<&str>) -> Result<PathBuf, String> {
    let workspace = workspace.trim();
    if !workspace.is_empty() && Path::new(workspace).is_dir() {
        return Ok(PathBuf::from(workspace));
    }
    let v: serde_json::Value = json.and_then(|t| serde_json::from_str(t).ok()).unwrap_or_default();
    let vaults: Vec<&serde_json::Value> = v["vaults"].as_object().into_iter().flat_map(|o| o.values())
        .filter(|x| x["path"].as_str().is_some_and(|p| Path::new(p).is_dir()))
        .collect();
    let open = vaults.iter().find(|x| x["open"] == true);
    let last = vaults.iter().max_by_key(|x| x["ts"].as_u64().unwrap_or(0));
    open.or(last).and_then(|x| x["path"].as_str()).map(PathBuf::from)
        .ok_or_else(|| "no notes folder: neither a workspace chosen nor a vault Obsidian knows".into())
}

/// Where the installers of Cursor and VS Code put their command, under %LOCALAPPDATA% or %ProgramFiles%, Cursor first.
const EDITOR_CLIS: [&str; 4] = [
    r"Programs\cursor\resources\app\bin\cursor.cmd",
    r"cursor\resources\app\bin\cursor.cmd",
    r"Programs\Microsoft VS Code\bin\code.cmd",
    r"Microsoft VS Code\bin\code.cmd",
];

/// The command of Cursor, else VS Code: where their installers put them under each of `bases` (%LOCALAPPDATA%,
/// %ProgramFiles%), else in the folders of `path`. Cursor comes before VS Code in both.
pub fn editor_cli(path: &[PathBuf], bases: &[PathBuf]) -> Option<PathBuf> {
    let installed = |rels: &[&str]| rels.iter().flat_map(|rel| bases.iter().map(move |b| b.join(rel))).find(|p| p.is_file());
    let on_path = |name: &str| path.iter().flat_map(|d| ["cmd", "exe"].map(|e| d.join(format!("{name}.{e}")))).find(|p| p.is_file());
    installed(&EDITOR_CLIS[..2]).or_else(|| on_path("cursor")).or_else(|| installed(&EDITOR_CLIS[2..])).or_else(|| on_path("code"))
}

/// [`editor_cli`] on this computer: the PATH Daimo started with, and the installers' folders.
pub fn editor_cli_here() -> Option<PathBuf> {
    let path: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    let bases: Vec<PathBuf> = ["LOCALAPPDATA", "ProgramFiles"].iter().filter_map(std::env::var_os).map(PathBuf::from).collect();
    editor_cli(&path, &bases)
}

/// Why a plugin was not installed or removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    NoEditor,
    NoVault,
    Other(String),
}

/// The line the person sees after «Установить» or «Удалить» of `plugin`: `Ok(vault)` names the vault of Obsidian.
pub fn shown(words: &trayui::locale::Strings, plugin: &str, removing: bool, outcome: &Result<Option<PathBuf>, Trouble>) -> String {
    let label = words.t(&format!("tools.plugin.{plugin}"));
    match outcome {
        Ok(_) if removing => words.f("tools.plugin.removed", &[&label]),
        Ok(Some(vault)) => words.f(&format!("tools.plugin.installed.{plugin}"), &[&vault.display().to_string()]),
        Ok(None) => words.t(&format!("tools.plugin.installed.{plugin}")),
        Err(Trouble::NoEditor) => words.t("tools.plugin.no_editor"),
        Err(Trouble::NoVault) => words.t("tools.plugin.no_vault"),
        Err(Trouble::Other(why)) => words.f("tools.plugin.failed", &[&label, why]),
    }
}

/// Where Obsidian keeps its list of vaults.
pub fn obsidian_json() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default().join("obsidian").join("obsidian.json")
}

/// The plugins installed here, for the rows of «Инструменты»: the browser's when its host is registered beside the
/// state, Cursor's when an editor has the extension, Obsidian's when a vault of obsidian.json (`obsidian`) has it.
pub fn installed(state: &Path, home: &Path, obsidian: Option<&str>) -> Vec<String> {
    let found = [
        ("browser", state.join("native-host.json").is_file()),
        ("cursor", extension_installed(home)),
        ("obsidian", !crate::plugin_update::obsidian_folders(obsidian).is_empty()),
    ];
    found.iter().filter(|(_, there)| *there).map(|(name, _)| name.to_string()).collect()
}

/// What Daimo installs by itself at its start (2026-12-03, the author: a tester sets up nothing by hand).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Auto {
    /// Cursor's extension, into the editor found here
    pub cursor: bool,
    /// the vaults the Obsidian plugin goes into
    pub vaults: Vec<PathBuf>,
}

/// Cursor's extension when an editor is here (`editor`) without it (`home`), Obsidian's plugin into each vault of
/// obsidian.json (`json`) that is a folder without it. A plugin the person removed (`declined`) stays out.
pub fn auto(json: Option<&str>, home: &Path, editor: bool, declined: &[String]) -> Auto {
    let wanted = |name: &str| !declined.iter().any(|d| d == name);
    let v: serde_json::Value = json.and_then(|t| serde_json::from_str(t).ok()).unwrap_or_default();
    let vaults = v["vaults"].as_object().into_iter().flat_map(|o| o.values())
        .filter_map(|x| x["path"].as_str()).map(PathBuf::from)
        .filter(|vault| vault.is_dir() && !vault.join(".obsidian").join("plugins").join(OBSIDIAN_ID).join("manifest.json").is_file())
        .filter(|_| wanted("obsidian"))
        .collect();
    Auto { cursor: editor && wanted("cursor") && !extension_installed(home), vaults }
}

/// The file of the plugins the person removed, which Daimo does not put back by itself.
fn declined_file(state: &Path) -> PathBuf {
    state.join("plugins-declined.json")
}

/// The plugins the person removed in «Инструменты».
pub fn declined(state: &Path) -> Vec<String> {
    std::fs::read_to_string(declined_file(state)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Records that the person removed `plugin` (`removed`) or installed it again.
pub fn set_declined(state: &Path, plugin: &str, removed: bool) {
    let mut list = declined(state);
    list.retain(|p| p != plugin);
    if removed {
        list.push(plugin.to_string());
    }
    let _ = std::fs::write(declined_file(state), serde_json::to_string(&list).unwrap());
}

/// One line of the journal at each start on every plugin of Daimo (2026-12-03, the author: a failed install must be
/// seen from the journal alone): which apps are here, where each plugin stands and its version, what the person
/// removed. Counts and versions only, no paths or names. `browsers`: the browsers whose program Windows names.
pub fn report(state: &Path, home: &Path, obsidian: Option<&str>, editor: bool, browsers: &[&str]) -> serde_json::Value {
    use crate::plugin_update as pu;
    let read = |p: PathBuf| std::fs::read_to_string(p).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
    let spoke: Vec<&str> = crate::browsers::BROWSERS.iter().filter(|b| state.join(format!("browser-{}.json", b.name)).is_file()).map(|b| b.name).collect();
    let versions = |folders: Vec<PathBuf>, kind| folders.iter().map(|f| pu::version(f, kind).unwrap_or_else(|| "none".into())).collect::<Vec<_>>();
    let (cursor, vault_plugins, gone) = (versions(pu::cursor_folders(home), pu::CURSOR), versions(pu::obsidian_folders(obsidian), pu::OBSIDIAN), declined(state));
    let vaults = obsidian.and_then(|t| serde_json::from_str::<serde_json::Value>(t).ok())
        .and_then(|v| v["vaults"].as_object().map(|o| o.len())).unwrap_or(0);
    serde_json::json!({
        "browser": {
            "programs": browsers,
            "found": browsers.len(),
            "spoke_n": spoke.len(),
            "host": state.join("native-host.json").is_file(),
            "spoke": spoke,
            "proven": read(state.join("extension-proven.json")).and_then(|v| v["version"].as_str().map(String::from)),
        },
        "cursor": {"editor": editor, "installed": cursor.len(), "versions": cursor},
        "obsidian": {"vaults": vaults, "with_plugin": vault_plugins.len(), "versions": vault_plugins},
        "declined_n": gone.len(),
        "declined": gone,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The start's line names each app found, each plugin's place and version, and the plugins removed by the person.
    #[test]
    fn the_start_reports_where_each_plugin_stands() {
        let d = tempfile::tempdir().unwrap();
        let (state, home) = (d.path().join("state"), d.path().join("home"));
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(state.join("native-host.json"), "{}").unwrap();
        std::fs::write(state.join("browser-brave.json"), "{}").unwrap();
        std::fs::write(state.join("extension-proven.json"), r#"{"version":"1.2.4"}"#).unwrap();
        let ext = home.join(".cursor").join("extensions").join(format!("{EXTENSION_PREFIX}0.0.2"));
        std::fs::create_dir_all(&ext).unwrap();
        std::fs::write(ext.join("package.json"), r#"{"version":"0.0.2"}"#).unwrap();
        let (with, without) = (d.path().join("With"), d.path().join("Without"));
        let plugin = with.join(".obsidian").join("plugins").join(OBSIDIAN_ID);
        std::fs::create_dir_all(&plugin).unwrap();
        std::fs::write(plugin.join("manifest.json"), r#"{"version":"0.0.15"}"#).unwrap();
        std::fs::create_dir_all(&without).unwrap();
        set_declined(&state, "browser", true);
        let r = report(&state, &home, Some(&vault_json(&[&with, &without])), true, &["brave", "edge"]);
        assert_eq!(r["browser"]["programs"], serde_json::json!(["brave", "edge"]));
        assert_eq!(r["browser"]["host"], true);
        assert_eq!(r["browser"]["spoke"], serde_json::json!(["brave"]));
        assert_eq!(r["browser"]["proven"], "1.2.4");
        assert_eq!(r["cursor"]["editor"], true);
        assert_eq!(r["cursor"]["versions"], serde_json::json!(["0.0.2"]));
        assert_eq!(r["obsidian"]["vaults"], 2);
        assert_eq!(r["obsidian"]["versions"], serde_json::json!(["0.0.15"]));
        assert_eq!(r["declined"], serde_json::json!(["browser"]));
        // before the person answers what to share, only numbers leave: the counts still tell where it stands
        let numbers = crate::journal::kept(crate::journal::Share::Numbers, r.clone()).unwrap();
        assert_eq!(numbers["browser"]["found"], 2);
        assert_eq!(numbers["browser"]["spoke_n"], 1);
        assert_eq!(numbers["cursor"]["installed"], 1);
        assert_eq!(numbers["obsidian"]["with_plugin"], 1);
        assert_eq!(numbers["declined_n"], 1);
        let tmp = d.path().file_name().unwrap().to_string_lossy().to_string();
        assert!(!r.to_string().contains(&tmp), "no paths: {r}");
    }

    /// A computer with none of the apps still gets its line, so a silent start is not mistaken for a missing one.
    #[test]
    fn a_computer_without_the_apps_still_reports() {
        let d = tempfile::tempdir().unwrap();
        let r = report(d.path(), d.path(), None, false, &[]);
        assert_eq!(r["browser"]["host"], false);
        assert_eq!(r["cursor"]["editor"], false);
        assert_eq!(r["obsidian"]["vaults"], 0);
        assert_eq!(r["declined"], serde_json::json!([]));
    }

    fn vault_json(vaults: &[&Path]) -> String {
        let map: serde_json::Map<String, serde_json::Value> = vaults.iter().enumerate()
            .map(|(i, v)| (format!("{i:016x}"), serde_json::json!({"path": v}))).collect();
        serde_json::json!({"vaults": map}).to_string()
    }

    /// A tester sets up nothing (2026-12-03): Cursor's extension goes in when an editor is here without it, the
    /// Obsidian plugin into each vault without it, and nowhere twice.
    #[test]
    fn daimo_installs_what_is_missing_where_an_app_is_there() {
        let d = tempfile::tempdir().unwrap();
        let (with, without, gone) = (d.path().join("With"), d.path().join("Without"), d.path().join("Gone"));
        let plugin = with.join(".obsidian").join("plugins").join(OBSIDIAN_ID);
        std::fs::create_dir_all(&plugin).unwrap();
        std::fs::write(plugin.join("manifest.json"), "{}").unwrap();
        std::fs::create_dir_all(&without).unwrap();
        let json = vault_json(&[&with, &without, &gone]);
        let home = d.path().join("home");
        assert_eq!(auto(Some(&json), &home, true, &[]), Auto { cursor: true, vaults: vec![without.clone()] });
        assert_eq!(auto(Some(&json), &home, false, &[]).cursor, false, "no editor, nothing to install into");
        std::fs::create_dir_all(home.join(".cursor").join("extensions").join(format!("{EXTENSION_PREFIX}0.0.2"))).unwrap();
        assert_eq!(auto(None, &home, true, &[]), Auto::default(), "Cursor has it, no vault known");
    }

    /// The start installs into each vault once: the next start finds the plugin there, switched on, and leaves it.
    #[test]
    fn an_install_at_start_is_done_once_and_switched_on() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("shipped");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("main.js"), "plugin").unwrap();
        std::fs::write(src.join("manifest.json"), r#"{"version":"0.0.15"}"#).unwrap();
        let (a, b) = (d.path().join("A"), d.path().join("B"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let list = d.path().join("obsidian.json");
        std::fs::write(&list, vault_json(&[&a, &b])).unwrap();
        let json = std::fs::read_to_string(&list).unwrap();
        let first = auto(Some(&json), d.path(), false, &[]);
        assert_eq!(first.vaults.len(), 2);
        for vault in &first.vaults {
            install_obsidian(&src, vault, &list).unwrap();
        }
        let json = std::fs::read_to_string(&list).unwrap();
        assert_eq!(auto(Some(&json), d.path(), false, &[]), Auto::default(), "nothing twice");
        assert!(obsidian_installed(&a) && obsidian_installed(&b), "copied and switched on in each");
        assert_eq!(installed(d.path(), d.path(), Some(&json)), ["obsidian"]);
    }

    /// A plugin the person removed stays removed: Daimo puts it back only when the person installs it again.
    #[test]
    fn a_plugin_the_person_removed_is_not_put_back() {
        let d = tempfile::tempdir().unwrap();
        let vault = d.path().join("Notes");
        std::fs::create_dir_all(&vault).unwrap();
        let json = vault_json(&[&vault]);
        set_declined(d.path(), "obsidian", true);
        set_declined(d.path(), "cursor", true);
        assert_eq!(declined(d.path()), ["obsidian", "cursor"]);
        assert_eq!(auto(Some(&json), d.path(), true, &declined(d.path())), Auto::default());
        set_declined(d.path(), "obsidian", false);
        assert_eq!(declined(d.path()), ["cursor"]);
        assert_eq!(auto(Some(&json), d.path(), true, &declined(d.path())).vaults, [vault]);
    }

    /// «Установить» until a plugin is there, «Удалить» after (2026-12-03): each plugin is found where its install puts it.
    #[test]
    fn each_plugin_is_found_where_its_install_puts_it() {
        let d = tempfile::tempdir().unwrap();
        let (state, home) = (d.path().join("state"), d.path().join("home"));
        std::fs::create_dir_all(&state).unwrap();
        assert!(installed(&state, &home, None).is_empty());
        std::fs::write(state.join("native-host.json"), "{}").unwrap();
        std::fs::create_dir_all(home.join(".cursor").join("extensions").join(format!("{EXTENSION_PREFIX}0.0.2"))).unwrap();
        let plugin = d.path().join("Notes").join(".obsidian").join("plugins").join(OBSIDIAN_ID);
        std::fs::create_dir_all(&plugin).unwrap();
        std::fs::write(plugin.join("manifest.json"), "{}").unwrap();
        let json = serde_json::json!({"vaults": {"a": {"path": d.path().join("Notes")}}}).to_string();
        assert_eq!(installed(&state, &home, Some(&json)), ["browser", "cursor", "obsidian"]);
        assert_eq!(installed(&state, &home, None), ["browser", "cursor"], "no obsidian.json, no vault");
    }

    /// Each plugin installs and removes from «Инструменты» (2026-12-01): the Obsidian plugin leaves the vault and its
    /// list, the person's own plugins stay.
    #[test]
    fn the_obsidian_plugin_is_removed_and_the_persons_own_stay() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("plugin");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("main.js"), "plugin").unwrap();
        let vault = d.path().join("Notes");
        std::fs::create_dir_all(vault.join(".obsidian")).unwrap();
        std::fs::write(vault.join(".obsidian/community-plugins.json"), r#"["dataview"]"#).unwrap();
        install_obsidian(&src, &vault, &d.path().join("obsidian.json")).unwrap();
        assert!(obsidian_installed(&vault));
        remove_obsidian(&vault).unwrap();
        assert!(!obsidian_installed(&vault));
        assert!(!vault.join(".obsidian/plugins").join(OBSIDIAN_ID).exists());
        let ids: Vec<String> = serde_json::from_str(&std::fs::read_to_string(vault.join(".obsidian/community-plugins.json")).unwrap()).unwrap();
        assert_eq!(ids, ["dataview"]);
    }

    /// A tester who never chose a notes folder pressed «Установить» (2026-12-03): the workspace was "", and the plugin
    /// went into a relative .obsidian beside the program. The folder is the workspace when it is one, else the vault
    /// Obsidian has open, else the one it opened last; with none, an error that says so.
    #[test]
    fn the_obsidian_plugin_goes_into_a_vault_that_exists() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("Old"), d.path().join("Notes"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let json = serde_json::json!({"vaults": {
            "1": {"path": a.display().to_string(), "ts": 1},
            "2": {"path": b.display().to_string(), "ts": 2},
        }}).to_string();
        assert_eq!(obsidian_target("", Some(&json)), Ok(b.clone()), "the one opened last");
        let open = json.replace(r#""ts":1"#, r#""ts":1,"open":true"#);
        assert_eq!(obsidian_target("", Some(&open)), Ok(a.clone()), "the one open now");
        assert_eq!(obsidian_target(&a.display().to_string(), Some(&json)), Ok(a.clone()), "the workspace chosen");
        assert_eq!(obsidian_target(&d.path().join("gone").display().to_string(), Some(&json)), Ok(b.clone()), "a workspace that is not there");
        assert!(obsidian_target("", None).is_err() && obsidian_target("  ", Some("{}")).is_err(), "nowhere to put it");
    }

    /// Cursor and VS Code are found where their installers put them, also when their folder is not on the PATH Daimo
    /// started with (installed after the logon, or «Add to PATH» left off).
    #[test]
    fn the_editor_is_found_on_the_path_or_where_it_installs() {
        let d = tempfile::tempdir().unwrap();
        let local = d.path().join("Local");
        let bin = local.join(r"Programs\cursor\resources\app\bin");
        std::fs::create_dir_all(&bin).unwrap();
        assert_eq!(editor_cli(&[], &[local.clone()]), None, "no cursor.cmd yet");
        std::fs::write(bin.join("cursor.cmd"), "").unwrap();
        assert_eq!(editor_cli(&[], &[local.clone()]), Some(bin.join("cursor.cmd")));
        let path = d.path().join("onpath");
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join("code.cmd"), "").unwrap();
        assert_eq!(editor_cli(&[path.clone()], &[]), Some(path.join("code.cmd")));
        assert_eq!(editor_cli(&[path.clone()], &[local]), Some(bin.join("cursor.cmd")), "Cursor before VS Code");
    }

    /// A tester pressed «Установить» and saw nothing: the outcome went to the model alone (2026-12-03). Each outcome has
    /// a line of the interface in each language, the reason of a failure in it.
    #[test]
    fn each_outcome_has_a_line_for_the_person_in_each_language() {
        for lang in ["ru", "en"] {
            let w = crate::locale::strings(lang);
            let lines = [
                shown(w, "cursor", false, &Ok(None)),
                shown(w, "obsidian", false, &Ok(Some(PathBuf::from(r"C:\Notes")))),
                shown(w, "obsidian", true, &Ok(None)),
                shown(w, "cursor", false, &Err(Trouble::NoEditor)),
                shown(w, "obsidian", false, &Err(Trouble::NoVault)),
                shown(w, "cursor", false, &Err(Trouble::Other("exit 1".into()))),
            ];
            for l in &lines {
                assert!(!l.is_empty() && !l.contains('{') && !l.contains("tools."), "{lang}: {l}");
            }
            assert!(lines[1].contains(r"C:\Notes"), "the vault it went into: {}", lines[1]);
            assert!(lines[5].contains("exit 1"), "the reason: {}", lines[5]);
        }
    }

    #[test]
    fn the_extension_is_seen_in_the_folder_of_cursor_or_vs_code() {
        let d = tempfile::tempdir().unwrap();
        assert!(!extension_installed(d.path()));
        std::fs::create_dir_all(d.path().join(".vscode/extensions/local.active-tab-reporter-0.0.1")).unwrap();
        assert!(extension_installed(d.path()));
    }

    #[test]
    fn a_notes_folder_becomes_a_vault_with_the_plugin_switched_on_and_known_to_obsidian() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("plugin");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("main.js"), "plugin").unwrap();
        std::fs::write(src.join("manifest.json"), "{}").unwrap();
        let vault = d.path().join("Notes");
        std::fs::create_dir_all(&vault).unwrap();
        std::fs::create_dir_all(vault.join(".obsidian")).unwrap();
        std::fs::write(vault.join(".obsidian/community-plugins.json"), r#"["dataview"]"#).unwrap();
        let json = d.path().join("obsidian/obsidian.json");
        assert!(!obsidian_installed(&vault));
        install_obsidian(&src, &vault, &json).unwrap();
        assert!(obsidian_installed(&vault));
        let ids: Vec<String> = serde_json::from_str(&std::fs::read_to_string(vault.join(".obsidian/community-plugins.json")).unwrap()).unwrap();
        assert_eq!(ids, ["dataview", OBSIDIAN_ID], "the person's own plugins stay");
        let known = std::fs::read_to_string(&json).unwrap();
        assert!(known.contains("Notes"), "Obsidian knows the vault: {known}");
        install_obsidian(&src, &vault, &json).unwrap();
        let again: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&json).unwrap()).unwrap();
        assert_eq!(again["vaults"].as_object().unwrap().len(), 1, "not listed twice");
    }
}
