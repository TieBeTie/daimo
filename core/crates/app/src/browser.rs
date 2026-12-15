//! The person's browser: one for the voice assistant, the same for `[[goto: browser | URL]]`, web_search, web_fetch
//! and the extension (`current`): the one the person asked for (the user config `browser`, set by a phrase or
//! `[[set: browser = chrome]]`), else the one they work in now (the browser window nearest the front), else the
//! default browser of Windows (the ProgId of the https link,
//! HKCU\Software\Microsoft\Windows\Shell\Associations\UrlAssociations\https\UserChoice). Nothing found is written
//! back. A named browser (`brave`, `chrome`, `edge`, `firefox`) opens that one. The program of a browser is the open command of its
//! ProgId (HKEY_CLASSES_ROOT\PROGID\shell\open\command).

use std::path::PathBuf;

use crate::browsers::{self, Base};

/// The browsers Daimo names, in the order the menu and the grammar list them (the one table, browsers.rs).
pub const NAMES: [&str; browsers::BROWSERS.len()] = browsers::NAMES;

/// The browser of a ProgId, None for one Daimo does not know.
pub fn name_of_prog_id(prog_id: &str) -> Option<&'static str> {
    browsers::by_prog_id(prog_id).map(|b| b.name)
}

/// The program of an open command: `"C:\…\chrome.exe" --single-argument %1` or `C:\…\x.exe %1`.
pub fn exe_of(command: &str) -> Option<PathBuf> {
    let command = command.trim();
    let exe = match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?,
        None => &command[..command.to_lowercase().find(".exe")? + ".exe".len()],
    };
    (!exe.is_empty()).then(|| PathBuf::from(exe))
}

/// The one browser of the voice assistant, for goto, web_search, web_fetch and the extension alike: the one the person
/// asked for (`asked`, the user config `browser`), else the one they work in now (in `windows`, the list of
/// windows::snapshot, front first, the window of a known browser nearest the front), else the default of Windows.
pub fn pick(asked: &str, windows: &str, default: impl FnOnce() -> Option<String>) -> Option<&'static str> {
    let in_use = || {
        windows.split("; ").find_map(|w| {
            let title = w.trim_start_matches('*');
            let title = title.rsplit_once(" @ ").map_or(title, |(t, _)| t);
            browsers::BROWSERS.iter().filter_map(|b| Some((b.name, b.title?)))
                .find(|(_, mark)| title.ends_with(mark.trim_start_matches(" - "))).map(|(name, _)| name)
        })
    };
    NAMES.iter().copied().find(|n| *n == asked.trim()).or_else(in_use).or_else(|| default().as_deref().and_then(name_of_prog_id))
}

/// [`pick`] on this computer now, with the user config of `config` (the standard file; the user's is read beside it).
/// Nothing is written: a browser found here is not one the person asked for.
pub fn current(config: &std::path::Path) -> Option<&'static str> {
    let asked = crate::config::read(config).and_then(|v| v["browser"].as_str().map(String::from)).unwrap_or_default();
    pick(&asked, &crate::windows::snapshot(), default_prog_id)
}

/// The name of a browser as the person knows it (a product name, the same in every language).
pub fn label(name: &str) -> &'static str {
    browsers::by_name(name).map_or("", |b| b.label)
}

/// The part of a window title that names the browser, for the list of windows; one not known matches no title.
pub fn title_mark(name: &str) -> &'static str {
    browsers::by_name(name).and_then(|b| b.title).unwrap_or("\u{0}")
}

/// Opens `url` in the browser `name`, through the program of its ProgId; false when it is not found (the caller then
/// lets Windows open the link).
pub fn launch(name: &str, url: &str) -> bool {
    launch_in(name, None, url)
}

/// Opens `url` in the profile `profile` (its folder, `Profile 1`) of a Chromium browser; None: the browser's own choice.
pub fn launch_in(name: &str, profile: Option<&str>, url: &str) -> bool {
    launch_or_why(name, profile, url).is_ok()
}

/// [`launch_in`], with why it failed: no program (each place Windows was asked) or the start refused.
pub fn launch_or_why(name: &str, profile: Option<&str>, url: &str) -> Result<(), String> {
    let exe = program_or_why(name)?;
    let profile = profile.filter(|_| browsers::by_name(name).is_some_and(|b| b.chromium));
    spawn::command(&exe).args(launch_args(profile, url)).spawn().map(|_| ()).map_err(|e| format!("{}: {e}", exe.display()))
}

/// The arguments of a browser opening `url` in `profile`.
fn launch_args(profile: Option<&str>, url: &str) -> Vec<String> {
    profile.map(|p| format!("--profile-directory={p}")).into_iter().chain([url.to_string()]).collect()
}

/// The folder of the user data of a Chromium browser, where its `Local State` and profiles are.
pub fn user_data(name: &str) -> Option<PathBuf> {
    let (base, folder) = browsers::by_name(name)?.user_data?;
    let base = std::env::var_os(match base { Base::Local => "LOCALAPPDATA", Base::Roaming => "APPDATA" })?;
    Some(PathBuf::from(base).join(folder))
}

/// The profiles of a `Local State`: (folder, name), the last used first, then by folder.
pub fn profiles_of(local_state: &str) -> Vec<(String, String)> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(local_state) else { return Vec::new() };
    let last = v["profile"]["last_used"].as_str().unwrap_or("");
    let mut out: Vec<(String, String)> = v["profile"]["info_cache"].as_object().map(|o| {
        o.iter().map(|(dir, p)| (dir.clone(), p["name"].as_str().unwrap_or(dir).to_string())).collect()
    }).unwrap_or_default();
    out.sort_by_key(|(dir, _)| (dir != last, dir.clone()));
    out
}

/// The profiles of a browser on this computer (none for Firefox or a browser not installed).
pub fn profiles(name: &str) -> Vec<(String, String)> {
    user_data(name).and_then(|d| std::fs::read_to_string(d.join("Local State")).ok()).map(|t| profiles_of(&t)).unwrap_or_default()
}

/// The profile the person chose (the user config `browser_profile`), None for the browser's own choice.
pub fn profile(config: &std::path::Path) -> Option<String> {
    crate::config::read(config).and_then(|v| v["browser_profile"].as_str().map(String::from)).filter(|p| !p.is_empty())
}

/// The program of a browser by its name.
pub fn program(name: &str) -> Option<PathBuf> {
    program_or_why(name).ok()
}

/// The ProgId of the default browser of Windows (newest_choice of its two keys).
pub fn default_prog_id() -> Option<String> {
    const KEY: &str = r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\https";
    let read = |sub: &str| crate::registry::get(crate::registry::Root::User, &format!(r"{KEY}\{sub}"), "ProgId");
    newest_choice(read(r"UserChoiceLatest\ProgId"), read("UserChoice"))
}

/// Windows 11 keeps the ProgId of the default browser in UserChoiceLatest\ProgId and may leave UserChoice behind (a
/// report from Windows 11 25H2: hermes-agent issue 107854): the newer one (`latest`) wins, the older is the fallback.
pub fn newest_choice(latest: Option<String>, old: Option<String>) -> Option<String> {
    latest.filter(|id| !id.is_empty()).or(old).filter(|id| !id.is_empty())
}

/// The program of a browser from what Windows says of it, in order: the command of its ProgId, then its App Paths
/// under the user's and the machine's keys (`places`: where, what was read). The first that is a file (`is_file`)
/// wins; none gives each place with what it held, for the journal (a tester's Edge, 2026-12-02, failed four times
/// with no reason written).
pub fn choose_program(places: &[(String, Option<String>)], is_file: impl Fn(&std::path::Path) -> bool) -> Result<PathBuf, String> {
    let mut seen = Vec::new();
    for (place, held) in places {
        match held.as_deref().and_then(exe_of) {
            Some(exe) if is_file(&exe) => return Ok(exe),
            Some(exe) => seen.push(format!("{place}: {} is not a file", exe.display())),
            None => seen.push(format!("{place}: {}", held.as_deref().filter(|h| !h.trim().is_empty()).unwrap_or("nothing"))),
        }
    }
    Err(seen.join("; "))
}

/// The places Windows names the program of browser `name` in, with what each holds (see [`choose_program`]).
fn program_places(name: &str) -> Vec<(String, Option<String>)> {
    use crate::registry::{get, Root};
    let Some(b) = browsers::by_name(name) else { return Vec::new() };
    // Firefox's and Vivaldi's carry a hash of the install folder: the default's, when the default is that browser
    let prog_id = default_prog_id().filter(|id| name_of_prog_id(id) == Some(name)).unwrap_or_else(|| b.prog_id.to_string());
    let app_paths = format!(r"Software\Microsoft\Windows\CurrentVersion\App Paths\{}", b.exe);
    vec![
        (format!("ProgId {prog_id}"), get(Root::Classes, &format!("{prog_id}\\shell\\open\\command"), "")),
        ("App Paths HKCU".into(), get(Root::User, &app_paths, "")),
        ("App Paths HKLM".into(), get(Root::Machine, &app_paths, "")),
    ]
}

/// The program of browser `name`, or where Windows was asked and what it said.
pub fn program_or_why(name: &str) -> Result<PathBuf, String> {
    if browsers::by_name(name).is_none() {
        return Err(format!("{name}: not a browser Daimo knows"));
    }
    choose_program(&program_places(name), |p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places(prog: Option<&str>, user: Option<&str>, machine: Option<&str>) -> Vec<(String, Option<String>)> {
        [("ProgId MSEdgeHTM", prog), ("App Paths HKCU", user), ("App Paths HKLM", machine)].iter()
            .map(|(w, v)| (w.to_string(), v.map(String::from))).collect()
    }

    /// Edge with no command under its ProgId is still found by App Paths, which every browser installer writes.
    #[test]
    fn a_browser_without_its_prog_id_is_found_by_app_paths() {
        let edge = r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe";
        let there = |p: &std::path::Path| p == std::path::Path::new(edge);
        assert_eq!(choose_program(&places(None, None, Some(edge)), there), Ok(PathBuf::from(edge)));
        assert_eq!(choose_program(&places(Some(r#""C:\old\msedge.exe" --single-argument %1"#), None, Some(&format!("\"{edge}\""))), there), Ok(PathBuf::from(edge)),
            "a ProgId left behind by an old install gives way to App Paths");
        assert_eq!(choose_program(&places(Some(&format!("\"{edge}\" --single-argument %1")), None, None), there), Ok(PathBuf::from(edge)), "the ProgId first");
    }

    /// Not found says where it looked and what each place held, so a tester's journal shows the cause.
    #[test]
    fn a_browser_not_found_says_each_place_and_what_it_held() {
        let why = choose_program(&places(Some(r#""C:\old\msedge.exe" %1"#), None, None), |_| false).unwrap_err();
        assert!(why.contains(r"ProgId MSEdgeHTM: C:\old\msedge.exe is not a file"), "{why}");
        assert!(why.contains("App Paths HKCU: nothing"), "{why}");
        assert!(why.contains("App Paths HKLM: nothing"), "{why}");
    }

    #[test]
    fn a_prog_id_names_its_browser() {
        assert_eq!(name_of_prog_id("ChromeHTML"), Some("chrome"));
        assert_eq!(name_of_prog_id("BraveHTML"), Some("brave"));
        assert_eq!(name_of_prog_id("MSEdgeHTM"), Some("edge"));
        assert_eq!(name_of_prog_id("FirefoxURL-308046B0AF4A39CB"), Some("firefox"));
        assert_eq!(name_of_prog_id("ChromeHTMLX"), None);
    }

    /// Testers work in other browsers on Chromium too (2026-12-03): Vivaldi's ProgId carries a hash after a dot, Opera's
    /// and Yandex's are plain.
    #[test]
    fn the_prog_ids_of_vivaldi_opera_and_yandex_name_them() {
        assert_eq!(name_of_prog_id("VivaldiHTM.FRPOPPWUSXRAKOOZQIDC2LTNWA"), Some("vivaldi"));
        assert_eq!(name_of_prog_id("OperaStable"), Some("opera"));
        assert_eq!(name_of_prog_id("YandexHTML"), Some("yandex"));
        assert_eq!(name_of_prog_id("SafariURL"), None);
    }

    /// Windows 11 keeps the default browser in UserChoiceLatestProgId and may leave UserChoice behind (a report from
    /// Windows 11 25H2, 2026): the newer key wins, the older is the fallback.
    #[test]
    fn the_default_browser_is_read_from_the_newer_key_first() {
        assert_eq!(newest_choice(Some("VivaldiHTM.X".into()), Some("ChromeHTML".into())).as_deref(), Some("VivaldiHTM.X"));
        assert_eq!(newest_choice(None, Some("ChromeHTML".into())).as_deref(), Some("ChromeHTML"));
        assert_eq!(newest_choice(Some(String::new()), Some("BraveHTML".into())).as_deref(), Some("BraveHTML"));
        assert_eq!(newest_choice(None, None), None);
    }

    #[test]
    fn the_program_is_read_from_its_open_command() {
        assert_eq!(exe_of(r#""C:\Program Files\Google\Chrome\Application\chrome.exe" --single-argument %1"#),
            Some(PathBuf::from(r"C:\Program Files\Google\Chrome\Application\chrome.exe")));
        assert_eq!(exe_of(r"C:\Apps\brave.exe %1"), Some(PathBuf::from(r"C:\Apps\brave.exe")));
        assert_eq!(exe_of(""), None);
    }

    /// One browser for the voice assistant, the same for goto, web_search, web_fetch and the extension: the one the
    /// person asked for, else the one they work in now (the window of a browser nearest the front), else the default
    /// of Windows (2026-12-01: a tester's goto opened Chrome while every web_search went to a default browser that was
    /// not there).
    #[test]
    fn the_browser_is_the_asked_one_then_the_one_in_use_then_the_default() {
        let windows = "*Notes - Vault - Obsidian 1.12 @ 0,0 900x1000; Page - Brave @ 900,0 1000x1000; Docs - Google Chrome @ 0,0 800x600";
        assert_eq!(pick("chrome", windows, || Some("BraveHTML".into())), Some("chrome"), "asked");
        assert_eq!(pick("", windows, || Some("ChromeHTML".into())), Some("brave"), "the one nearest the front");
        assert_eq!(pick("", "Docs - Google Chrome @ 0,0 1x1; Page - Brave @ 0,0 1x1", || None), Some("chrome"));
        assert_eq!(pick("", "*Bing - Personal - Microsoft\u{200b} Edge @ 0,0 1x1", || None), Some("edge"));
        assert_eq!(pick("", "Mozilla Firefox @ 0,0 1x1", || None), Some("firefox"));
        assert_eq!(pick("", "Edge cases.md - Vault - Obsidian 1.12 @ 0,0 1x1", || Some("ChromeHTML".into())), Some("chrome"),
            "a note named Edge is no browser: the default");
        assert_eq!(pick("", "", || Some("MSEdgeHTM".into())), Some("edge"));
        assert_eq!(pick("", "", || None), None);
        assert_eq!(pick("safari", "", || Some("BraveHTML".into())), Some("brave"), "an unknown name: as if none was asked");
        assert_eq!(pick("", "", || Some("SafariURL".into())), None);
        assert_eq!(pick("", "Start - Vivaldi @ 0,0 1x1", || None), Some("vivaldi"));
        assert_eq!(pick("", "Speed Dial - Opera @ 0,0 1x1", || None), Some("opera"));
        assert_eq!(pick("opera", "", || None), Some("opera"), "asked");
    }

    /// The profiles of a Chromium browser come from its `Local State` (profile.info_cache: the folder and the name the
    /// person gave it), the last used first; an extension is loaded in one profile, so the page of extensions and the
    /// pages open in the profile chosen (2026-12-01).
    #[test]
    fn the_profiles_are_read_from_local_state_the_last_used_first() {
        let local_state = r#"{"profile": {"last_used": "Profile 1", "info_cache": {
            "Default": {"name": "Личный"}, "Profile 1": {"name": "Работа"}}}}"#;
        assert_eq!(profiles_of(local_state), [("Profile 1".to_string(), "Работа".to_string()), ("Default".to_string(), "Личный".to_string())]);
        assert!(profiles_of("not json").is_empty());
        assert_eq!(launch_args(Some("Profile 1"), "chrome://extensions"), ["--profile-directory=Profile 1", "chrome://extensions"]);
        assert_eq!(launch_args(None, "https://a.b"), ["https://a.b"]);
    }

    /// The browser in use is not written into the user config: written, it would be taken for one the person asked for.
    #[test]
    fn finding_the_browser_writes_nothing() {
        let d = tempfile::tempdir().unwrap();
        let config = d.path().join("config.json");
        std::fs::write(&config, r#"{"browser": ""}"#).unwrap();
        let _ = current(&config);
        assert_eq!(std::fs::read_to_string(&config).unwrap(), r#"{"browser": ""}"#);
    }
}
