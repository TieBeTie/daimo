//! The installation itself, without a screen: unpack the program, write the folder of notes, fetch the models, make
//! the shortcut, register the removal. The window and the console only report what happens here.

use std::path::{Path, PathBuf};
use std::process::Command;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use crate::wizard::Stage;
use crate::{places_in, program_url, this_level, with_workspace, Places};

pub struct Options {
    /// a zip of the program at hand (a test in Windows Sandbox); None: the latest release
    pub from_zip: Option<PathBuf>,
    /// the folder the program goes into; None: the usual place on drive C:
    pub into: Option<PathBuf>,
    /// the folder of notes; None: Documents\Daimo
    pub notes: Option<PathBuf>,
    /// nothing at logon, not in the list of programs, not started
    pub trial: bool,
    /// a shortcut on the desktop besides the one in Start (the checkbox of the installer)
    pub desktop: bool,
    /// pause and stop, pressed in the menu while the files come
    pub control: Arc<Control>,
}

/// What the person pressed during the transfer: every read waits while paused and fails once stopped.
#[derive(Debug, Default)]
pub struct Control {
    pub paused: AtomicBool,
    pub stopped: AtomicBool,
}

/// The error of a transfer the person stopped.
pub const STOPPED: &str = "stopped by the person";

#[derive(Debug, Clone)]
pub enum Event {
    Status(String),
    /// models fetched of models to fetch, and the file just done
    Progress { fetched: usize, total: usize, file: String },
    /// a stage of the installation begins
    Stage(Stage),
    /// bytes of the transfer of this stage, and of all of it (0: unknown)
    Bytes { done: u64, total: u64 },
}

pub fn env_dir(key: &str) -> Result<PathBuf, String> {
    std::env::var_os(key).map(PathBuf::from).ok_or(format!("{key} is not set"))
}

pub fn the_places(into: Option<&Path>) -> Result<Places, String> {
    Ok(places_in(into, &env_dir("LOCALAPPDATA")?, &env_dir("APPDATA")?))
}

/// The folder notes go to when the user chose none.
pub fn default_notes() -> PathBuf {
    spawn::names::folder_in(&env_dir("USERPROFILE").unwrap_or_default().join("Documents"))
}

/// A reader that adds what it reads to a shared count of bytes.
struct Counted {
    inner: Box<dyn std::io::Read>,
    seen: Arc<AtomicU64>,
    control: Arc<Control>,
}

impl std::io::Read for Counted {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        while self.control.paused.load(Ordering::Relaxed) && !self.control.stopped.load(Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(PAUSE_POLL_MS));
        }
        if self.control.stopped.load(Ordering::Relaxed) {
            return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, STOPPED));
        }
        let n = self.inner.read(buf)?;
        self.seen.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

/// Runs a transfer while a second thread reports its bytes five times a second.
fn watching<T>(report: &(dyn Fn(Event) + Sync), seen: &AtomicU64, total: u64, work: impl FnOnce() -> T) -> T {
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            while !stop.load(Ordering::Relaxed) {
                report(Event::Bytes { done: seen.load(Ordering::Relaxed), total });
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        });
        let out = work();
        stop.store(true, Ordering::Relaxed);
        report(Event::Bytes { done: seen.load(Ordering::Relaxed), total });
        out
    })
}

/// Installs and returns the exe of the program.
pub fn install(o: &Options, report: &(dyn Fn(Event) + Sync)) -> Result<PathBuf, String> {
    let level = this_level();
    let places = the_places(o.into.as_deref())?;
    report(Event::Status(format!("Installing the build {} into {}", level.name(), places.program.display())));

    // 1. the program
    report(Event::Stage(Stage::Download));
    let temporary;
    let zip = match &o.from_zip {
        Some(z) => z.as_path(),
        None => {
            report(Event::Status("Downloading the program".into()));
            let mut temp = tempfile::Builder::new().prefix("daimo-install-").suffix(".zip")
                .tempfile().map_err(|e| e.to_string())?;
            let (body, size) = models::http_get_sized(&program_url(level))?;
            let seen = Arc::new(AtomicU64::new(0));
            let mut body = Counted { inner: body, seen: seen.clone(), control: o.control.clone() };
            watching(report, &seen, size.unwrap_or(0), || std::io::copy(&mut body, temp.as_file_mut()).map_err(|e| e.to_string()))?;
            temporary = temp.into_temp_path();
            temporary.as_ref()
        }
    };
    report(Event::Stage(Stage::Unpack));
    report(Event::Status("Unpacking the program".into()));
    // the version in a folder of its own (versions.rs): the next ones are unpacked beside it
    std::fs::create_dir_all(&places.program).map_err(|e| e.to_string())?;
    let _lock = lock_installation(&places.program)?;
    let version_dir = crate::versions::unpack(&places.program, zip, env!("CARGO_PKG_VERSION"))?;

    // 2. the folder of notes
    std::fs::create_dir_all(&places.settings).map_err(|e| e.to_string())?;
    let user = places.settings.join("config.json");
    let old = std::fs::read_to_string(&user).ok();
    let fallback = default_notes();
    let locale = if crate::russian_person() { "ru" } else { "en" };
    let config = config_for_install(old.as_deref(), o.notes.as_deref(), &fallback, locale);
    if o.notes.is_none() && existing_string(old.as_deref(), "workspace").is_none() {
        let _ = std::fs::create_dir_all(&fallback);
    }
    std::fs::write(&user, config).map_err(|e| e.to_string())?;

    // 3. the models
    let voice = version_dir.join("voice");
    let text = std::fs::read_to_string(voice.join("catalog.json")).map_err(|e| format!("catalog.json: {e}"))?;
    let manifest: models::Manifest = serde_json::from_str(&text).map_err(|e| format!("catalog.json: {e}"))?;
    report(Event::Stage(Stage::Models));
    let todo = models::missing(&manifest, &voice);
    let (total, bytes) = (todo.len(), todo.iter().map(|e| e.size).sum::<u64>());
    report(Event::Progress { fetched: 0, total, file: String::new() });
    // every file read counts into one total of bytes, so the bar moves inside a large file too
    let seen = Arc::new(AtomicU64::new(0));
    let counted = {
        let (seen, control) = (seen.clone(), o.control.clone());
        move |url: &str| -> Result<Box<dyn std::io::Read>, String> {
            Ok(Box::new(Counted { inner: models::http_get(url)?, seen: seen.clone(), control: control.clone() }))
        }
    };
    let done = std::sync::atomic::AtomicUsize::new(0);
    watching(report, &seen, bytes, || {
        models::fetch(&manifest, &voice, &counted, &|e| {
            let n = done.fetch_add(1, Ordering::Relaxed) + 1;
            report(Event::Progress { fetched: n, total, file: e.path.clone() });
        })
    })?;

    crate::versions::mark_ready(&version_dir)?;

    // 4. Start, the list of programs and logon (the first start is the «Окей» of the end): through the launcher kept
    // in the program folder, which starts the newest complete version
    report(Event::Stage(Stage::Shortcut));
    report(Event::Status("Making the shortcut".into()));
    let exe = spawn::names::core_in(&version_dir);
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let launcher = places.program.join(spawn::names::LAUNCHER);
    if me != launcher {
        std::fs::copy(&me, &launcher).map_err(|e| e.to_string())?;
    }
    if o.trial {
        return Ok(exe);
    }
    shortcut(&launcher)?;
    if o.desktop {
        write_shortcut(&desktop_folder()?, &launcher)?;
    }
    // ticked or not, the choice is made: an update does not put the shortcut on the desktop again
    std::fs::write(places.program.join(SHORTCUTS_MADE), "").map_err(|e| e.to_string())?;
    register_removal(&places)?;
    autostart(&launcher);
    if let Ok(desktop) = desktop_folder() {
        retire_old_launcher(&places.program, &desktop, &launcher);
    }
    // started by the installer at the «Окей» of its end
    Ok(exe)
}

fn existing_string(config: Option<&str>, key: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(config?).ok()?;
    value[key].as_str().filter(|text| !text.trim().is_empty()).map(str::to_owned)
}

fn config_for_install(old: Option<&str>, chosen: Option<&Path>, fallback: &Path, locale: &str) -> String {
    let workspace = chosen.map(|path| path.to_string_lossy().into_owned())
        .or_else(|| existing_string(old, "workspace"))
        .unwrap_or_else(|| fallback.to_string_lossy().into_owned());
    let config = with_workspace(old, &workspace);
    let language = existing_string(old, "locale").filter(|lang| matches!(lang.as_str(), "ru" | "en"));
    crate::with_locale(Some(&config), language.as_deref().unwrap_or(locale))
}

#[cfg(test)]
mod settings_tests {
    use super::*;

    #[test]
    fn retrying_staging_cleans_the_archive_without_touching_a_ready_version() {
        let d = tempfile::tempdir().unwrap();
        let ready = d.path().join("app-0.1.11");
        std::fs::create_dir(&ready).unwrap();
        crate::versions::mark_ready(&ready).unwrap();
        let sentinel = ready.join("existing");
        std::fs::write(&sentinel, "already installed").unwrap();
        let zip = d.path().join("cached.zip");
        std::fs::write(&zip, "should not unpack").unwrap();
        assert_eq!(stage_in(d.path(), &zip, "v0.1.11").unwrap(), ready);
        assert!(sentinel.is_file());
        assert!(!zip.exists());
    }

    #[test]
    fn reinstall_uses_the_existing_workspace_and_language_unless_a_workspace_was_selected() {
        const OLD: &str = r#"{"workspace":"D:/Notes","locale":"en","rate_percent":30}"#;
        let defaults = Path::new("C:/Documents/Daimo");
        let config: serde_json::Value = serde_json::from_str(&config_for_install(Some(OLD), None, defaults, "ru")).unwrap();
        assert_eq!(config, serde_json::json!({"workspace":"D:/Notes","locale":"en","rate_percent":30}));
        let config: serde_json::Value = serde_json::from_str(
            &config_for_install(Some(OLD), Some(Path::new("E:/Chosen")), defaults, "ru")
        ).unwrap();
        assert_eq!(config["workspace"], "E:/Chosen");
        assert_eq!(config["locale"], "en");
    }
}

/// Applies an update Daimo fetched (app/src/update.rs): waits for the Daimo of this folder to end, unpacks the zip
/// over the program (files are added and replaced, none removed: what lies beside stays), fetches the models the new
/// catalog.json names that are missing, and starts Daimo again. The settings in %APPDATA%\Daimo are not touched.
/// `start`: Daimo starts again after it (an update asked from the menu); false when it is applied on quitting.
pub fn update(zip: &Path, start: bool) -> Result<PathBuf, String> {
    let program = program_folder_of_this_exe().ok_or("this is not the installer kept beside an installed program")?;
    let exe = spawn::names::core_in(&program);
    // the Daimo of this folder ends by itself after asking for the update; one that hangs is stopped after the wait
    let wait = format!(
        "$p = Get-Process daimo-core,tutor-core -ErrorAction SilentlyContinue | Where-Object {{ $_.Path -like '{}\\*' }}; if ($p) {{ $p | Wait-Process -Timeout {UPDATE_WAIT_S} -ErrorAction SilentlyContinue; $p | Stop-Process -Force -ErrorAction SilentlyContinue }}",
        program.display().to_string().replace('\'', "''")
    );
    let _ = hidden("powershell").args(["-NoProfile", "-Command", &wait]).status();
    let result = (|| {
        let parent = program.parent().ok_or("no folder above the program")?;
        let tar = Path::new(&std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())).join(r"System32\tar.exe");
        let ok = hidden(&tar.to_string_lossy()).arg("-x").arg("-f").arg(zip).arg("-C").arg(parent).status().map_err(|e| e.to_string())?;
        if !ok.success() {
            return Err(format!("{} did not unpack into {}", zip.display(), parent.display()));
        }
        let voice = program.join("voice");
        let text = std::fs::read_to_string(voice.join("catalog.json")).map_err(|e| format!("catalog.json: {e}"))?;
        let manifest: models::Manifest = serde_json::from_str(&text).map_err(|e| format!("catalog.json: {e}"))?;
        models::fetch(&manifest, &voice, &models::http_get, &|_| {})?;
        Ok(())
    })();
    // started again whatever happened: an update that failed leaves the old Daimo, which runs
    if let Err(e) = &result {
        let _ = std::fs::write(program.join("update.log"), format!("{} {e}\n", zip.display()));
    } else {
        let _ = std::fs::remove_file(zip);
    }
    if start {
        spawn::command(&exe).current_dir(exe.parent().unwrap()).spawn().map_err(|e| e.to_string())?;
    }
    result.map(|_| exe)
}

/// How often a paused transfer looks whether it may go on, ms.
const PAUSE_POLL_MS: u64 = 200;

/// How long an update waits for Daimo to end by itself before it is stopped, s.
const UPDATE_WAIT_S: u32 = 30;

/// A command without a console window of its own.
fn hidden(program: &str) -> Command {
    let mut c = spawn::command(program);
    c
}

/// Where Windows keeps what a user starts at logon, and Daimo's value there (Tutor up to 0.1.45).
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "Daimo";
const OLD_RUN_VALUE: &str = "Tutor";

/// Daimo at logon, through the launcher. The value an installation up to 0.1.45 wrote goes: it would start Daimo twice.
fn autostart(launcher: &Path) {
    let _ = hidden("reg")
        .args(["add", RUN_KEY, "/v", RUN_VALUE, "/t", "REG_SZ", "/f", "/d"])
        .arg(format!("\"{}\" --launch", launcher.display()))
        .status();
    let _ = hidden("reg").args(["delete", RUN_KEY, "/v", OLD_RUN_VALUE, "/f"]).status();
}

/// Whether Daimo starts at logon (the person may have switched that off): its value is there, under either name.
fn starts_at_logon() -> bool {
    [RUN_VALUE, OLD_RUN_VALUE].iter().any(|value| {
        spawn::command("reg").args(["query", RUN_KEY, "/v", value]).output().is_ok_and(|o| o.status.success())
    })
}

/// The launcher (`daimo-setup --launch`, what Start and logon run): the program folder of the first versions moves
/// its folders into shared\ when a newer version is complete, the newest complete version starts, and the older ones
/// are removed (a folder still in use, renamed first, is left for the next start).
pub fn launch(chat: bool) -> Result<PathBuf, String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let root = me.parent().ok_or("no folder")?.to_path_buf();
    // an installation updated from a version without them gets its shortcuts here, once
    if let (Ok(programs), Ok(desktop)) = (start_programs(), desktop_folder()) {
        let _ = shortcuts_once(&root, &programs, &desktop, &me);
    }
    let Some(version) = crate::versions::newest_ready(&root) else {
        // only the first, flat layout: it starts as it is
        let exe = spawn::names::core_in(&root);
        start_or_open(&exe, running_under(&root.join("bin")), chat)?;
        return Ok(exe);
    };
    if !running_under(&root.join("bin")) {
        crate::versions::migrate_flat(&root)?;
    }
    let dir = root.join(crate::versions::folder_name(&version));
    let exe = spawn::names::core_in(&dir);
    start_or_open(&exe, running_under(&dir), chat)?;
    let old: Vec<PathBuf> = crate::versions::to_remove(&root, &version).into_iter().filter(|d| !running_under(d)).collect();
    crate::versions::remove(&old);
    Ok(exe)
}

/// What a click on the shortcut does, by whether this Daimo runs already.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Launch {
    /// started; `chat`: with its chat open
    Start { chat: bool },
    /// the running Daimo is asked to open its chat
    OpenChat,
    Nothing,
}

/// A shortcut (`--chat`) opens the chat, started or running. Logon (no `--chat`) starts Daimo without a window.
pub fn launch_plan(running: bool, chat: bool) -> Launch {
    match (running, chat) {
        (false, chat) => Launch::Start { chat },
        (true, true) => Launch::OpenChat,
        (true, false) => Launch::Nothing,
    }
}

/// The file beside the launcher that says the shortcuts of this version were made: an update makes the desktop
/// shortcut once, and one the person deleted is not made again.
pub const SHORTCUTS_MADE: &str = "shortcuts-made";

/// The shortcuts in Start and on the desktop, made once for an installation that has none of the kind yet (the
/// first versions had Start only). Whether they were made now.
fn shortcuts_once(root: &Path, programs: &Path, desktop: &Path, launcher: &Path) -> Result<bool, String> {
    let mark = root.join(SHORTCUTS_MADE);
    if mark.exists() {
        return Ok(false);
    }
    // Start again too: its shortcut of the first versions opened no chat
    write_shortcut(programs, launcher)?;
    write_shortcut(desktop, launcher)?;
    std::fs::write(&mark, "").map_err(|e| format!("{}: {e}", mark.display()))?;
    Ok(true)
}

fn start_or_open(exe: &Path, running: bool, chat: bool) -> Result<(), String> {
    match launch_plan(running, chat) {
        Launch::Start { chat } => {
            let mut c = spawn::command(exe);
            c.current_dir(exe.parent().unwrap());
            if chat {
                c.arg("--chat");
            }
            c.spawn().map_err(|e| e.to_string())?;
        }
        // a Daimo older than the event does not hear it: its chat stays where it is until it is updated
        Launch::OpenChat => {
            trayui::open_chat::ask(trayui::open_chat::EVENT);
        }
        Launch::Nothing => {}
    }
    Ok(())
}

fn lock_installation(root: &Path) -> Result<std::fs::File, String> {
    let lock = std::fs::File::options().create(true).truncate(false).read(true).write(true)
        .open(root.join(".stage.lock")).map_err(|error| error.to_string())?;
    lock.try_lock().map_err(|error| format!("installation lock: {error}"))?;
    Ok(lock)
}

/// Unpacks a release Daimo fetched beside the running version and marks it ready once its models are in
/// (`daimo-setup --stage <zip> <tag>`): the next start is the new version, nothing is asked and nothing stops.
pub fn stage(zip: &Path, tag: &str) -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let root = exe.parent().ok_or("no folder")?;
    stage_in(root, zip, tag)
}

fn stage_in(root: &Path, zip: &Path, tag: &str) -> Result<PathBuf, String> {
    let _lock = lock_installation(root)?;
    let name = crate::versions::folder_name(tag);
    let version = crate::versions::version_of(&name).ok_or("invalid release version")?;
    let dir = root.join(&name);
    if dir.join(crate::versions::READY).is_file() {
        let _ = std::fs::remove_file(zip);
        return Ok(dir);
    }

    let dir = crate::versions::unpack(root, zip, version)?;
    let voice = dir.join("voice");
    let text = std::fs::read_to_string(voice.join("catalog.json")).map_err(|e| format!("catalog.json: {e}"))?;
    let manifest: models::Manifest = serde_json::from_str(&text).map_err(|e| format!("catalog.json: {e}"))?;
    models::fetch(&manifest, &voice, &models::http_get, &|_| {})?;
    crate::versions::mark_ready(&dir)?;
    // the first, flat installs started Daimo itself: from now on the launcher does (it moves their folders over)
    let launcher = root.join(spawn::names::LAUNCHER);
    let _ = shortcut(&launcher);
    if starts_at_logon() {
        autostart(&launcher);
    }
    let _ = std::fs::remove_file(zip);
    Ok(dir)
}

/// An installation made up to 0.1.45 kept its launcher as tutor-setup.exe. Once Start, logon and "Installed apps"
/// point at the new one, the shortcut on the desktop is pointed at it too (where the person has one) and the old
/// file goes.
fn retire_old_launcher(root: &Path, desktop: &Path, launcher: &Path) {
    let old = root.join(spawn::names::OLD_LAUNCHER);
    if !old.is_file() {
        return;
    }
    if desktop.join("Daimo.lnk").is_file() {
        let _ = write_shortcut(desktop, launcher);
    }
    let _ = std::fs::remove_file(old);
}

/// Whether a Daimo runs from inside `dir`.
fn running_under(dir: &Path) -> bool {
    let mut prefix = dir.as_os_str().to_os_string();
    prefix.push("\\");
    let script = r#"
        if (Get-Process daimo-core,tutor-core -ErrorAction SilentlyContinue | Where-Object {
            $_.Path -and $_.Path.StartsWith($env:DAIMO_PROCESS_DIR, [StringComparison]::OrdinalIgnoreCase)
        }) { 'yes' }
    "#;
    hidden("powershell").args(["-NoProfile", "-Command", script]).env("DAIMO_PROCESS_DIR", prefix)
        .output().is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("yes"))
}

/// Windows owns the location of per-user Start shortcuts, including redirected profiles.
#[cfg(windows)]
fn start_programs() -> Result<PathBuf, String> {
    known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_Programs, "the Start menu")
}

/// The person's desktop, where Windows keeps it (OneDrive may move it).
#[cfg(windows)]
fn desktop_folder() -> Result<PathBuf, String> {
    known_folder(&windows_sys::Win32::UI::Shell::FOLDERID_Desktop, "the desktop")
}

#[cfg(windows)]
fn known_folder(id: &windows_sys::core::GUID, what: &str) -> Result<PathBuf, String> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{KF_FLAG_DONT_VERIFY, SHGetKnownFolderPath};

    let mut folder = std::ptr::null_mut();
    // The shell allocates and NUL-terminates the returned folder string.
    unsafe {
        let result = SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY as u32, std::ptr::null_mut(), &mut folder);
        if result < 0 || folder.is_null() {
            return Err(format!("the folder of {what} is unavailable (HRESULT {result:#x})"));
        }
        let len = (0..).find(|&i| *folder.add(i) == 0).unwrap();
        let path = PathBuf::from(std::ffi::OsString::from_wide(std::slice::from_raw_parts(folder, len)));
        CoTaskMemFree(folder.cast());
        Ok(path)
    }
}

#[cfg(not(windows))]
fn start_programs() -> Result<PathBuf, String> {
    Err("no Windows Start menu".into())
}

#[cfg(not(windows))]
fn desktop_folder() -> Result<PathBuf, String> {
    Err("no Windows desktop".into())
}

fn shortcut(launcher: &Path) -> Result<(), String> {
    write_shortcut(&start_programs()?, launcher)
}

fn write_shortcut(programs: &Path, launcher: &Path) -> Result<(), String> {
    std::fs::create_dir_all(programs).map_err(|e| e.to_string())?;
    let script = r#"
        $ErrorActionPreference = 'Stop'
        $link = (New-Object -ComObject WScript.Shell).CreateShortcut($env:DAIMO_LINK)
        $link.TargetPath = $env:DAIMO_EXE
        $link.Arguments = '--launch --chat'
        $link.WorkingDirectory = Split-Path -Parent $env:DAIMO_EXE
        $link.IconLocation = $env:DAIMO_EXE + ',0'
        $link.Description = 'Daimo'
        $link.Save()
    "#;
    let result = hidden("powershell").args(["-NoProfile", "-Command", script])
        .env("DAIMO_LINK", programs.join("Daimo.lnk"))
        .env("DAIMO_EXE", launcher)
        .output().map_err(|e| e.to_string())?;
    if !result.status.success() {
        return Err(format!("the shortcut in {} was not made: {}", programs.display(), String::from_utf8_lossy(&result.stderr).trim()));
    }
    Ok(())
}

const UNINSTALL_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Daimo";
/// The key an installation up to 0.1.45 registered itself under: removed, or "Installed apps" would list Daimo twice.
const OLD_UNINSTALL_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Tutor";

/// The line Windows runs from "Installed apps" to remove the program.
pub fn uninstall_string(program: &Path) -> String {
    format!("\"{}\" --uninstall", program.join(spawn::names::LAUNCHER).display())
}

/// The installer stays beside the program as daimo-setup.exe and is registered as its uninstaller.
fn register_removal(places: &Places) -> Result<(), String> {
    let entries = [
        ("DisplayName", "Daimo".to_string()),
        ("Publisher", "Ramazan Kozhagulov".to_string()),
        ("InstallLocation", places.program.display().to_string()),
        ("DisplayIcon", places.program.join(spawn::names::LAUNCHER).display().to_string()),
        ("UninstallString", uninstall_string(&places.program)),
    ];
    for (name, value) in entries {
        let status = hidden("reg")
            .args(["add", UNINSTALL_KEY, "/v", name, "/t", "REG_SZ", "/f", "/d"])
            .arg(value)
            .status()
            .map_err(|e| e.to_string())?;
        if !status.success() {
            return Err(format!("could not register Daimo in Installed apps: {name}"));
        }
    }
    let _ = hidden("reg").args(["delete", OLD_UNINSTALL_KEY, "/f"]).status();
    Ok(())
}

/// Removes the program, its shortcut, logon and its entry in the list of programs. `purge` also removes the
/// settings and the data (chats, caches). The installer runs from inside the program folder, so the folder is
/// removed by a command that waits for this process to end.
pub fn uninstall(purge: bool) -> Result<(), String> {
    let program = program_folder_of_this_exe().ok_or("this is not the installer kept beside an installed program")?;
    let places = the_places(program.parent())?;
    // only the tutor of this folder: a tutor run from elsewhere (the author's own) stays
    let stop = format!(
        "Get-Process daimo-core,tutor-core -ErrorAction SilentlyContinue | Where-Object {{ $_.Path -like '{}\\*' }} | Stop-Process -Force",
        program.display().to_string().replace('\'', "''")
    );
    let _ = hidden("powershell").args(["-NoProfile", "-Command", &stop]).status();
    for value in [RUN_VALUE, OLD_RUN_VALUE] {
        let _ = hidden("reg").args(["delete", RUN_KEY, "/v", value, "/f"]).status();
    }
    for key in [UNINSTALL_KEY, OLD_UNINSTALL_KEY] {
        let _ = hidden("reg").args(["delete", key, "/f"]).status();
    }
    // Also remove shortcuts made by older setups in the default path.
    let default_start = env_dir("APPDATA")?.join(r"Microsoft\Windows\Start Menu\Programs");
    for dir in [start_programs().unwrap_or_else(|_| default_start.clone()), default_start] {
        for name in ["Daimo.lnk", "Tutor.lnk"] {
            let _ = std::fs::remove_file(dir.join(name));
        }
    }
    if let Ok(desktop) = desktop_folder() {
        let _ = std::fs::remove_file(desktop.join("Daimo.lnk"));
    }
    let mut folders = vec![program];
    if purge {
        folders.extend([places.settings.clone(), places.data.clone()]);
    }
    let removes: Vec<String> = folders.iter().map(|f| format!("rmdir /s /q \"{}\"", f.display())).collect();
    hidden("cmd")
        .args(["/C", &format!("ping -n 3 127.0.0.1 >nul & {}", removes.join(" & "))])
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// The folder this installer lies in when it was installed beside the program (None when run from elsewhere).
fn program_folder_of_this_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    // the first, flat layout, or versions side by side
    (spawn::names::core_in(dir).is_file() || crate::versions::newest_ready(dir).is_some()).then(|| dir.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The person, 2026-12-06: a click on the shortcut opens the chat whether Daimo runs or not.
    #[test]
    fn a_click_on_the_shortcut_opens_the_chat_started_or_running() {
        assert_eq!(launch_plan(false, true), Launch::Start { chat: true }, "not running: started with its chat");
        assert_eq!(launch_plan(true, true), Launch::OpenChat, "running: its chat comes to the front");
    }

    #[test]
    fn logon_starts_daimo_without_a_window_and_leaves_a_running_one_alone() {
        assert_eq!(launch_plan(false, false), Launch::Start { chat: false });
        assert_eq!(launch_plan(true, false), Launch::Nothing);
    }

    #[test]
    fn the_uninstaller_is_the_installer_left_beside_the_program() {
        assert_eq!(uninstall_string(Path::new("D:/Apps/Daimo")), "\"D:/Apps/Daimo\\daimo-setup.exe\" --uninstall");
    }
}


#[cfg(all(test, windows))]
mod shortcut_tests {
    use super::*;

    #[test]
    fn the_start_shortcut_uses_the_installed_launcher_and_its_icon() {
        let d = tempfile::tempdir().unwrap();
        let programs = d.path().join("Test's Start Menu");
        let program = d.path().join("Test's installation");
        std::fs::create_dir_all(&program).unwrap();
        let launcher = program.join("daimo-setup.exe");
        std::fs::copy(std::env::current_exe().unwrap(), &launcher).unwrap();

        write_shortcut(&programs, &launcher).unwrap();
        let link = programs.join("Daimo.lnk");
        assert!(link.is_file());
        let test = r#"
            $ErrorActionPreference = 'Stop'
            $s = (New-Object -ComObject WScript.Shell).CreateShortcut($env:DAIMO_LINK)
            if ($s.TargetPath -ne $env:DAIMO_EXE -or $s.Arguments -ne '--launch --chat') { exit 1 }
            if ($s.Description -ne 'Daimo' -or $s.WorkingDirectory -ne (Split-Path -Parent $env:DAIMO_EXE)) { exit 2 }
            if (($s.IconLocation -split ',\s*')[0] -ne $env:DAIMO_EXE) { exit 3 }
        "#;
        assert!(hidden("powershell").args(["-NoProfile", "-Command", test])
            .env("DAIMO_LINK", link).env("DAIMO_EXE", launcher)
            .status().unwrap().success());
    }

    /// The person, 2026-12-06: those who installed Daimo already get the desktop shortcut with the update, once.
    #[test]
    fn an_update_puts_the_shortcut_on_the_desktop_once() {
        let d = tempfile::tempdir().unwrap();
        let (root, programs, desktop) = (d.path().join("Daimo"), d.path().join("Start"), d.path().join("Desktop"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&desktop).unwrap();
        let launcher = root.join("daimo-setup.exe");
        std::fs::copy(std::env::current_exe().unwrap(), &launcher).unwrap();

        assert_eq!(shortcuts_once(&root, &programs, &desktop, &launcher), Ok(true), "the first start of the new version");
        assert!(desktop.join("Daimo.lnk").is_file(), "on the desktop");
        assert!(programs.join("Daimo.lnk").is_file(), "and in Start");

        std::fs::remove_file(desktop.join("Daimo.lnk")).unwrap();
        assert_eq!(shortcuts_once(&root, &programs, &desktop, &launcher), Ok(false), "the next starts");
        assert!(!desktop.join("Daimo.lnk").exists(), "a shortcut the person deleted stays deleted");
    }

    #[test]
    fn the_launcher_of_an_older_installation_goes_and_the_desktop_shortcut_follows() {
        let d = tempfile::tempdir().unwrap();
        let (root, desktop, bare) = (d.path().join("Tutor"), d.path().join("Desktop"), d.path().join("No shortcut"));
        for folder in [&root, &desktop, &bare] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let (old, launcher) = (root.join("tutor-setup.exe"), root.join("daimo-setup.exe"));
        std::fs::copy(std::env::current_exe().unwrap(), &old).unwrap();
        std::fs::copy(std::env::current_exe().unwrap(), &launcher).unwrap();
        write_shortcut(&desktop, &old).unwrap();

        retire_old_launcher(&root, &desktop, &launcher);
        assert!(!old.exists(), "the old launcher is gone");
        let test = "if ((New-Object -ComObject WScript.Shell).CreateShortcut($env:DAIMO_LINK).TargetPath -ne $env:DAIMO_EXE) { exit 1 }";
        assert!(hidden("powershell").args(["-NoProfile", "-Command", test])
            .env("DAIMO_LINK", desktop.join("Daimo.lnk")).env("DAIMO_EXE", &launcher)
            .status().unwrap().success(), "the shortcut on the desktop starts the new launcher");

        std::fs::write(&old, "").unwrap();
        retire_old_launcher(&root, &bare, &launcher);
        assert!(!old.exists());
        assert!(!bare.join("Daimo.lnk").exists(), "no shortcut is made where the person has none");
    }

    #[test]
    fn a_fresh_installation_counts_as_made_and_an_update_adds_nothing() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("Daimo");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(SHORTCUTS_MADE), "").unwrap(); // the installer, with the checkbox unticked
        let launcher = root.join("daimo-setup.exe");
        assert_eq!(shortcuts_once(&root, &d.path().join("Start"), &d.path().join("Desktop"), &launcher), Ok(false));
        assert!(!d.path().join("Desktop").join("Daimo.lnk").exists());
    }
}
