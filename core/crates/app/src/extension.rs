//! Daimo's browser extension (browser-extension/, Chromium MV3) and its native messaging host
//! (tutor-browser-host.exe). There is no Chrome Web Store entry: «Мастер» sets it up with the person.
//!
//! 1. The host is registered once for every browser on Chromium (browsers.rs; testers use many) under HKCU, which
//!    needs no rights of an administrator: a manifest beside the state (`native-host.json`) names the host's program
//!    and the extension's id, and each key of HOST_KEYS names the manifest. The registration is checked by reading the
//!    keys back, not by having written. The host learns which browser speaks from the processes above it.
//! 2. An unpacked extension cannot be added by a program, the person loads it: «Мастер» opens the browser's page of
//!    extensions, copies the folder to the clipboard and shows the three steps.
//! 3. The proof is the extension's first message to the host after that moment (the host writes
//!    `browser-<name>.json` in the state folder at each message of tabs), within `welcome_extension_wait_s`.
//! 4. The version proven is kept (`extension-proven.json`). The first start of a new version of Daimo sets up again an
//!    extension set up before and not proven with the extension it ships (`due_again`).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use serde_json::{json, Value};

/// The name of the native messaging host, the one the extension calls (background.js `sendNativeMessage`).
pub const HOST: &str = "local.tutor.browser";

/// Where each browser looks for a host of the user. Sources: Chrome for Developers, «Native messaging», Windows:
/// HKEY_CURRENT_USER\Software\Google\Chrome\NativeMessagingHosts\<name>; Microsoft Learn, «Native messaging»
/// (Edge): HKEY_CURRENT_USER\Software\Microsoft\Edge\NativeMessagingHosts\<name>; Brave keeps the Chromium layout
/// under its own vendor folder, Software\BraveSoftware\Brave-Browser. Vivaldi and Opera read Chrome's key (Opera
/// Help, «Passing Messages in Extensions»; KeePassXC's troubleshooting guide for Vivaldi), Edge falls back to Chromium's
/// and Chrome's. Yandex's own key is a guess of its vendor folder (not confirmed, 2026-12-03); a key no browser reads
/// costs nothing.
pub const HOST_KEYS: [(&str, &str); 5] = [
    ("chrome", r"Software\Google\Chrome\NativeMessagingHosts"),
    ("chromium", r"Software\Chromium\NativeMessagingHosts"),
    ("brave", r"Software\BraveSoftware\Brave-Browser\NativeMessagingHosts"),
    ("edge", r"Software\Microsoft\Edge\NativeMessagingHosts"),
    ("yandex", r"Software\Yandex\YandexBrowser\NativeMessagingHosts"),
];

/// The id Chromium gives an extension with a `key` in its manifest: the first 16 bytes of the SHA-256 of the public
/// key (the base64 of `key`, DER), each half-byte written as a letter from `a` (0) to `p` (15).
pub fn id_of_key(key_b64: &str) -> Option<String> {
    use base64::Engine as _;
    use sha2::Digest as _;
    let der = base64::engine::general_purpose::STANDARD.decode(key_b64.trim()).ok()?;
    let hash = sha2::Sha256::digest(&der);
    Some(hash[..16].iter().flat_map(|b| [b >> 4, b & 0xf]).map(|n| char::from(b'a' + n)).collect())
}

/// The id of the extension in `folder` (its manifest.json `key`).
pub fn id_of(folder: &Path) -> Option<String> {
    let manifest: Value = serde_json::from_str(&std::fs::read_to_string(folder.join("manifest.json")).ok()?).ok()?;
    id_of_key(manifest["key"].as_str()?)
}

/// The manifest of the host: its program and the one extension that may call it.
pub fn host_manifest(program: &Path, id: &str) -> Value {
    json!({"name": HOST, "description": "Daimo: the tabs and the selection of the browser", "path": program,
        "type": "stdio", "allowed_origins": [format!("chrome-extension://{id}/")]})
}

/// Registers the host: the manifest written to `manifest`, the key of each browser of `keys` under HKCU naming it.
/// What comes back is checked by reading: the browsers whose key now names the manifest.
pub fn register(manifest: &Path, program: &Path, id: &str, keys: &[(&'static str, &str)]) -> Result<Vec<&'static str>, String> {
    let text = serde_json::to_string_pretty(&host_manifest(program, id)).map_err(|e| e.to_string())?;
    crate::welcome::save(manifest, text.as_bytes()).map_err(|e| format!("{}: {e}", manifest.display()))?;
    let path = manifest.to_string_lossy().to_string();
    for (_, key) in keys {
        crate::registry::set_user(&format!("{key}\\{HOST}"), "", &path)?;
    }
    Ok(registered(manifest, keys))
}

/// The browsers of `keys` whose host key names `manifest`, and the manifest is there.
pub fn registered(manifest: &Path, keys: &[(&'static str, &str)]) -> Vec<&'static str> {
    let path = manifest.to_string_lossy().to_string();
    keys.iter()
        .filter(|(_, key)| manifest.is_file() && crate::registry::get(crate::registry::Root::User, &format!("{key}\\{HOST}"), "").as_deref() == Some(path.as_str()))
        .map(|(name, _)| *name)
        .collect()
}

/// The file of the state that names the version of the extension last proven working (its first message came).
const PROVEN: &str = "extension-proven.json";

/// The version of the extension in `folder` (its manifest.json).
pub fn shipped_version(folder: &Path) -> Option<String> {
    let manifest: Value = serde_json::from_slice(&std::fs::read(folder.join("manifest.json")).ok()?).ok()?;
    manifest["version"].as_str().map(String::from)
}

/// The extension was set up here before (the host's manifest is in `state`) and the extension `shipped` was not proven
/// working since: it is set up again at the first start of a new version.
pub fn due_again(state: &Path, shipped: &str) -> bool {
    let proven = std::fs::read(state.join(PROVEN)).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    state.join("native-host.json").is_file() && proven.as_ref().and_then(|v| v["version"].as_str()) != Some(shipped)
}

/// The folder the person loads the extension from: in the state folder, so that it outlives the versions of Daimo
/// (the program's own folder, app-<version>, is deleted after an update and an extension loaded from it breaks).
pub fn loaded_folder(state: &Path) -> PathBuf {
    state.join("browser-extension")
}

/// Copies the shipped extension into `stable`, file by file where it differs; true when anything changed.
pub fn sync(shipped: &Path, stable: &Path) -> Result<bool, String> {
    std::fs::create_dir_all(stable).map_err(|e| e.to_string())?;
    let mut changed = false;
    for e in std::fs::read_dir(shipped).map_err(|e| format!("{}: {e}", shipped.display()))?.flatten() {
        let from = e.path();
        if !from.is_file() {
            continue;
        }
        let to = stable.join(e.file_name());
        let new = std::fs::read(&from).map_err(|e| e.to_string())?;
        if std::fs::read(&to).ok().as_deref() != Some(new.as_slice()) {
            std::fs::write(&to, new).map_err(|e| e.to_string())?;
            changed = true;
        }
    }
    Ok(changed)
}

/// What is wrong with the extension running in the browser (its last message, `snapshot`) against the one shipped:
/// None when they are the same version.
pub fn version_gap(snapshot: &Value, shipped: &str) -> Option<String> {
    match snapshot["version"].as_str() {
        Some(v) if v == shipped => None,
        Some(v) => Some(format!("running {v}, shipped {shipped}")),
        None => Some(format!("running a version too old to say it, shipped {shipped}")),
    }
}

/// The last message of the extension of `browser` (the host writes it at each message of tabs).
pub fn last_message(state: &Path, browser: &str) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(state.join(format!("browser-{browser}.json"))).ok()?).ok()
}

/// The last message of the extension of `browser`, only when it came at or after `since`.
pub fn last_message_since(state: &Path, browser: &str, since: SystemTime) -> Option<Value> {
    proven(state, browser, since).then(|| last_message(state, browser)).flatten()
}

/// Asks the extension of `browser` to reload itself from its folder (it gets the command at its next poll).
pub fn ask_reload(state: &Path, browser: &str) {
    let deadline = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_millis() as u64 + 30_000;
    let _ = std::fs::write(state.join(format!("browser-open-{browser}.json")), json!({"kind": "reload", "deadline": deadline}).to_string());
}

/// The extension removed: its host's manifest (the file the browser's key names) and the proof go, so nothing answers
/// for it and it is set up afresh. The unpacked extension itself the person removes on the browser's page.
pub fn remove(state: &Path) {
    let _ = std::fs::remove_file(state.join("native-host.json"));
    let _ = std::fs::remove_file(state.join(PROVEN));
}

/// The extension `shipped` sent its first message here (mark_proven).
pub fn is_proven(state: &Path, shipped: &str) -> bool {
    let proven = std::fs::read(state.join(PROVEN)).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    proven.as_ref().and_then(|v| v["version"].as_str()) == Some(shipped)
}

/// The extension `shipped` sent its first message: it is not set up again until a new one ships.
pub fn mark_proven(state: &Path, shipped: &str) {
    let _ = std::fs::write(state.join(PROVEN), json!({"version": shipped}).to_string());
}

/// The browsers that have the extension: each on Chromium whose extension ever spoke here (its `browser-<name>.json`),
/// and `current`, the one in use; each once.
pub fn installed_in(state: &Path, current: Option<&'static str>) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = current.into_iter().collect();
    for b in crate::browsers::BROWSERS.iter().filter(|b| b.chromium) {
        if !out.contains(&b.name) && state.join(format!("browser-{}.json", b.name)).is_file() {
            out.push(b.name);
        }
    }
    out
}

/// A browser the extension serves: one on Chromium (browsers.rs).
pub fn supported(browser: &'static str) -> Option<&'static str> {
    crate::browsers::by_name(browser).is_some_and(|b| b.chromium).then_some(browser)
}

/// The browser of the extension: the one browser of the voice assistant (browser::current, the same goto opens),
/// when the extension serves it. `config` is the standard config file.
pub fn browser(config: &Path) -> Option<&'static str> {
    crate::browser::current(config).and_then(supported)
}

fn snapshot(dir: &Path, browser: &str) -> Option<Value> {
    let data = std::fs::read(dir.join(format!("browser-{browser}.json"))).ok()?;
    let report: Value = serde_json::from_slice(&data).ok()?;
    (report["browser"] == browser && report["tabs"].is_array()).then_some(report)
}

/// The page of extensions of a browser, where developer mode and «Load unpacked» are.
pub fn extensions_page(browser: &str) -> String {
    format!("{}://extensions", crate::browsers::by_name(browser).map_or(browser, |b| b.scheme))
}

/// The extension spoke to the host of `browser` at or after `since`: the host's file of tabs is newer.
pub fn proven(state_dir: &Path, browser: &str, since: SystemTime) -> bool {
    std::fs::metadata(state_dir.join(format!("browser-{browser}.json"))).and_then(|m| m.modified()).is_ok_and(|t| t >= since)
        && snapshot(state_dir, browser).is_some()
}

/// The folder of the extension: beside the program in an installation (dist), in the repository otherwise.
pub fn folder(voice_dir: &Path) -> PathBuf {
    let exe = crate::config::exe_dir();
    crate::config::first_there(exe.parent().unwrap_or(&exe).join("browser-extension"), voice_dir.join("../browser-extension"))
}

/// The wait of «Мастер» for the first message of the extension.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wait {
    pub browser: &'static str,
    pub since: SystemTime,
    pub started: Instant,
    pub limit: Duration,
}

/// What one look at the wait found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Waiting,
    /// the extension spoke: `check browser_extension ok`
    Proven,
    /// no message within the limit: the person is asked what they see
    Ask,
}

impl Wait {
    pub fn look(&self, proven: bool) -> Look {
        match (proven, self.started.elapsed() >= self.limit) {
            (true, _) => Look::Proven,
            (false, true) => Look::Ask,
            (false, false) => Look::Waiting,
        }
    }
}

/// Puts `text` on the clipboard of Windows (the folder the person pastes into «Load unpacked»).
#[cfg(windows)]
pub fn copy(text: &str) -> Result<(), String> {
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    /// CF_UNICODETEXT of the standard clipboard formats. Source: Microsoft, «Standard Clipboard Formats».
    const CF_UNICODETEXT: u32 = 13;
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: the memory is locked while it is written, handed to the clipboard on success and freed otherwise
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return Err("the clipboard is busy".into());
        }
        EmptyClipboard();
        let memory = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2);
        if memory.is_null() {
            CloseClipboard();
            return Err("no memory for the clipboard".into());
        }
        let at = GlobalLock(memory).cast::<u16>();
        std::ptr::copy_nonoverlapping(wide.as_ptr(), at, wide.len());
        GlobalUnlock(memory);
        let set = !SetClipboardData(CF_UNICODETEXT, memory).is_null();
        if !set {
            GlobalFree(memory);
        }
        CloseClipboard();
        if set { Ok(()) } else { Err("the clipboard refused the text".into()) }
    }
}

#[cfg(not(windows))]
pub fn copy(_text: &str) -> Result<(), String> {
    Err("not available".into())
}

#[cfg(test)]
mod tests {

    use super::*;

    /// The page of extensions shows the name of the product: «Tutor browser context» made a tester's model look for
    /// «Тьютор» in the store (2026-12-01). The id comes from `key`, so a new name keeps it.
    /// Removing the extension takes its host away (the manifest the browser's key names) and forgets the proof, so that
    /// nothing answers for it any more and it is set up afresh next time.
    /// The extension is loaded from a folder that outlives the versions of Daimo (2026-12-02): each start copies the
    /// shipped extension there and says whether anything changed, so that the extension can reload itself.
    #[test]
    fn the_extension_is_kept_in_a_folder_that_outlives_the_versions() {
        let d = tempfile::tempdir().unwrap();
        let (shipped, stable) = (d.path().join("app-0.1.26/browser-extension"), d.path().join("state/browser-extension"));
        std::fs::create_dir_all(&shipped).unwrap();
        std::fs::write(shipped.join("manifest.json"), r#"{"version": "1.2.0"}"#).unwrap();
        std::fs::write(shipped.join("background.js"), "a").unwrap();
        assert_eq!(sync(&shipped, &stable), Ok(true), "copied the first time");
        assert_eq!(std::fs::read_to_string(stable.join("background.js")).unwrap(), "a");
        assert_eq!(sync(&shipped, &stable), Ok(false), "nothing new");
        std::fs::write(shipped.join("background.js"), "b").unwrap();
        assert_eq!(sync(&shipped, &stable), Ok(true), "a new version of a file");
        assert_eq!(std::fs::read_to_string(stable.join("background.js")).unwrap(), "b");
    }

    /// An extension that runs an older version than the one shipped, or one too old to say its version, is a failure of
    /// the update the journal must carry (2026-12-02).
    #[test]
    fn an_extension_behind_the_shipped_one_is_told() {
        assert_eq!(version_gap(&json!({"version": "1.2.0"}), "1.2.0"), None);
        assert_eq!(version_gap(&json!({"version": "1.1.0"}), "1.2.0").as_deref(), Some("running 1.1.0, shipped 1.2.0"));
        assert_eq!(version_gap(&json!({"tabs": []}), "1.2.0").as_deref(), Some("running a version too old to say it, shipped 1.2.0"));
    }

    #[test]
    fn removing_the_extension_takes_its_host_and_proof_away() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("native-host.json"), "{}").unwrap();
        mark_proven(d.path(), "1.1.0");
        remove(d.path());
        assert!(!d.path().join("native-host.json").exists());
        assert!(!is_proven(d.path(), "1.1.0"));
        remove(d.path()); // nothing there: no error
    }

    #[test]
    fn the_extension_is_proven_only_for_the_version_that_spoke() {
        let d = tempfile::tempdir().unwrap();
        assert!(!is_proven(d.path(), "1.1.0"), "never set up");
        mark_proven(d.path(), "1.1.0");
        assert!(is_proven(d.path(), "1.1.0"));
        assert!(!is_proven(d.path(), "1.2.0"), "a new extension ships: not proven yet");
    }

    #[test]
    fn the_extension_is_named_daimo_and_keeps_its_id() {
        let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../browser-extension");
        let manifest: Value = serde_json::from_str(&std::fs::read_to_string(folder.join("manifest.json")).unwrap()).unwrap();
        assert_eq!(manifest["name"], "Daimo");
        assert!(manifest["description"].as_str().unwrap().contains("Daimo"));
        assert_eq!(id_of(&folder).as_deref(), Some("blpgdaneolemjpjnclkekgdglkmkdhbd"), "the id the hosts already registered name");
    }

    #[test]
    fn the_extension_serves_the_chromium_browsers() {
        assert_eq!(supported("brave"), Some("brave"));
        assert_eq!(supported("edge"), Some("edge"));
        assert_eq!(supported("chrome"), Some("chrome"));
        assert_eq!(supported("firefox"), None);
        for b in ["vivaldi", "opera", "yandex"] {
            assert_eq!(supported(b), Some(b), "{b} is Chromium: the same unpacked extension");
        }
    }

    /// The host is registered once for every browser on Chromium (2026-12-03: testers use many). Chrome's key is in:
    /// Vivaldi and Opera read it (Opera Help, «Passing Messages in Extensions»; KeePassXC's guide for Vivaldi), Edge falls
    /// back to it (Microsoft Learn, «Native messaging»).
    #[test]
    fn the_host_keys_cover_every_chromium_browser() {
        let keys: Vec<&str> = HOST_KEYS.iter().map(|(_, k)| *k).collect();
        for k in [r"Software\Google\Chrome\NativeMessagingHosts", r"Software\Chromium\NativeMessagingHosts",
                  r"Software\BraveSoftware\Brave-Browser\NativeMessagingHosts", r"Software\Microsoft\Edge\NativeMessagingHosts",
                  r"Software\Yandex\YandexBrowser\NativeMessagingHosts"] {
            assert!(keys.contains(&k), "{k} in {keys:?}");
        }
    }

    fn repo() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../browser-extension")
    }

    /// The id comes from the key of the extension's own manifest, as Chromium computes it: the one the old host
    /// manifest of the repository names.
    #[test]
    fn the_id_of_the_extension_is_computed_from_its_key() {
        let id = id_of(&repo()).expect("manifest.json has a key");
        let old: Value = serde_json::from_str(&std::fs::read_to_string(repo().join("native-host.json")).unwrap()).unwrap();
        assert_eq!(format!("chrome-extension://{id}/"), old["allowed_origins"][0].as_str().unwrap());
        assert_eq!(id.len(), 32);
        assert_eq!(id_of_key("not base64!"), None);
    }

    /// An extension set up before is set up again once a new version of Daimo starts with an extension it has not
    /// seen working (2026-12-01: the testers' extensions were set up in the default browser of Windows, not in the
    /// one they use). One never set up is left to «Мастер», one proven with this version is left alone.
    #[test]
    fn an_extension_set_up_before_is_set_up_again_until_this_one_is_proven() {
        let d = tempfile::tempdir().unwrap();
        assert!(!due_again(d.path(), "1.1.0"), "never set up: «Мастер» offers it");
        std::fs::write(d.path().join("native-host.json"), "{}").unwrap();
        assert!(due_again(d.path(), "1.1.0"), "set up before this record existed");
        mark_proven(d.path(), "1.1.0");
        assert!(!due_again(d.path(), "1.1.0"));
        assert!(due_again(d.path(), "1.2.0"), "a new extension");
        assert_eq!(shipped_version(&repo()).as_deref(), Some("1.2.4"));
    }

    /// The host is registered under keys of a test (the real browsers' keys are not touched), and only what reads
    /// back counts as registered.
    #[test]
    fn the_host_is_registered_for_each_browser_and_checked_by_reading_back() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = dir.path().join("native-host.json");
        let root = format!("Software\\DaimoTest-{}", std::process::id());
        let (a, b) = (format!("{root}\\A\\NativeMessagingHosts"), format!("{root}\\B\\NativeMessagingHosts"));
        let keys: [(&'static str, &str); 2] = [("chrome", &a), ("edge", &b)];
        assert!(registered(&manifest, &keys).is_empty(), "nothing before");
        let program = dir.path().join("bin/tutor-browser-host.exe");
        assert_eq!(register(&manifest, &program, "abc", &keys), Ok(vec!["chrome", "edge"]));
        let written: Value = serde_json::from_str(&std::fs::read_to_string(&manifest).unwrap()).unwrap();
        assert_eq!(written, host_manifest(&program, "abc"));
        assert_eq!(written["allowed_origins"], json!(["chrome-extension://abc/"]));
        std::fs::remove_file(&manifest).unwrap();
        assert!(registered(&manifest, &keys).is_empty(), "a key without its manifest is not a registration");
        let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: the keys of this test only
        unsafe { windows_sys::Win32::System::Registry::RegDeleteTreeW(windows_sys::Win32::System::Registry::HKEY_CURRENT_USER, wide.as_ptr()) };
    }

    /// The extension loads from one folder in every browser that has it (2026-12-03: testers keep it in several): an
    /// update reaches each browser whose extension ever spoke, and the one in use, each once; Firefox never.
    #[test]
    fn an_update_reaches_every_browser_the_extension_spoke_from() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(installed_in(d.path(), Some("brave")), vec!["brave"], "the one in use, even before it spoke");
        for b in ["chrome", "vivaldi", "firefox"] {
            std::fs::write(d.path().join(format!("browser-{b}.json")), r#"{"tabs":[]}"#).unwrap();
        }
        std::fs::write(d.path().join("browser-open-edge.json"), "{}").unwrap();
        let mut got = installed_in(d.path(), Some("chrome"));
        got.sort();
        assert_eq!(got, vec!["chrome", "vivaldi"], "a command file is no extension, Firefox has none");
        assert!(installed_in(&d.path().join("none"), None).is_empty());
    }

    /// The proof is a message of the extension after the wait began; none within the limit asks the person.
    #[test]
    fn the_first_message_of_the_extension_is_the_proof() {
        let dir = tempfile::tempdir().unwrap();
        let since = SystemTime::now() - Duration::from_secs(1);
        assert!(!proven(dir.path(), "chrome", since));
        std::fs::write(dir.path().join("browser-chrome.json"), r#"{"browser":"chrome","tabs":[]}"#).unwrap();
        assert!(proven(dir.path(), "chrome", since));
        assert!(!proven(dir.path(), "chrome", SystemTime::now() + Duration::from_secs(60)), "an old message is no proof");
        let wait = Wait { browser: "chrome", since, started: Instant::now(), limit: Duration::from_secs(60) };
        assert_eq!((wait.look(false), wait.look(true)), (Look::Waiting, Look::Proven));
        let late = Wait { started: Instant::now() - Duration::from_secs(61), ..wait };
        assert_eq!(late.look(false), Look::Ask);
        assert_eq!(extensions_page("edge"), "edge://extensions");
        assert_eq!(extensions_page("vivaldi"), "vivaldi://extensions");
        assert_eq!(extensions_page("yandex"), "browser://extensions", "Yandex names its own pages browser://");
    }
}
