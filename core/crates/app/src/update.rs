//! Downloads the newest release, then unpacks it beside the running one. A rerun can resume the current archive.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// The newest release of Daimo, as GitHub answers it.
pub const LATEST: &str = "https://api.github.com/repos/TieBeTie/daimo/releases/latest";

/// The numbers of a version: "v0.1.3" and "0.1.3" are (0, 1, 3); anything else is none.
fn numbers(v: &str) -> Option<Vec<u64>> {
    v.trim().trim_start_matches('v').split('.').map(|p| p.parse().ok()).collect()
}

/// Whether the release `tag` is newer than the version `current` this program was built as.
pub fn newer(current: &str, tag: &str) -> bool {
    match (numbers(current), numbers(tag)) {
        (Some(a), Some(b)) => b > a,
        _ => false,
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}

struct Archive {
    size: u64,
    sha256: Option<String>,
}

impl Release {
    fn parse(text: &str) -> Result<Self, String> {
        let release: Self = serde_json::from_str(text).map_err(|error| error.to_string())?;
        if release.tag_name.strip_prefix('v').and_then(numbers).is_none_or(|v| v.len() != 3) {
            return Err("invalid version tag from GitHub".into());
        }
        Ok(release)
    }

    fn archive(&self, level: &str) -> Result<Archive, String> {
        let name = spawn::names::zip(level);
        let asset = self.assets.iter().find(|asset| asset.name == name && asset.size > 0)
            .ok_or_else(|| format!("missing archive {name} in {}", self.tag_name))?;
        let sha256 = asset.digest.as_deref().and_then(|digest| digest.strip_prefix("sha256:"))
            .filter(|hash| hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .map(str::to_ascii_lowercase);
        Ok(Archive { size: asset.size, sha256 })
    }
}

/// Where a check of the releases stands, for the row «Проверить обновления»: none yet, asking GitHub, nothing newer,
/// downloading a newer one (its share), a newer one ready, or failed with its reason.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Status {
    #[default]
    Idle,
    Checking,
    Latest,
    /// a download as it goes: its share, the bytes there and of the whole, and the bytes a second since it began
    Downloading { tag: String, percent: u8, done: u64, total: u64, per_s: u64 },
    Ready(String),
    Failed(String),
}

impl Status {
    /// The grey line under the row, in the language of the interface. A ready version restarts by itself in a quiet
    /// moment when the silent update is on, else it waits for the next start or the row of the menu.
    pub fn words(&self, silent: bool, locale: &str) -> String {
        let s = crate::locale::strings(locale);
        let version = |tag: &str| tag.trim_start_matches('v').to_string();
        match self {
            Status::Idle => String::new(),
            Status::Checking => s.t("update.status.checking"),
            Status::Latest => s.t("update.status.latest"),
            Status::Downloading { tag, percent, done, total, per_s } => {
                let mb = |bytes: u64| format!("{:.1}", bytes as f64 / (1024.0 * 1024.0)).replace('.', &s.t("size.point"));
                s.f("update.status.downloading", &[&version(tag), &percent.to_string(), &mb(*done), &mb(*total), &mb(*per_s)])
            }
            Status::Ready(_) if silent => s.t("update.status.restart"),
            Status::Ready(tag) => s.f("update.status.ready", &[&version(tag)]),
            Status::Failed(why) => s.f("update.status.failed", &[why]),
        }
    }
}

static STATUS: std::sync::Mutex<Status> = std::sync::Mutex::new(Status::Idle);

/// Where the check of this Daimo stands now.
pub fn status() -> Status {
    STATUS.lock().map(|s| s.clone()).unwrap_or_default()
}

/// The check of this Daimo has come to `s`.
pub fn report(s: Status) {
    if let Ok(mut now) = STATUS.lock() {
        *now = s;
    }
}

/// The loop of the background check: the first one after `first`, then one every `every`, and one at once whenever
/// `wake` is sent to (the row «Проверить обновления»). The check asked for and the one by the clock are the same.
pub fn run(first: std::time::Duration, every: std::time::Duration, wake: std::sync::mpsc::Receiver<()>, mut check: impl FnMut()) {
    use std::sync::mpsc::RecvTimeoutError;
    let mut wait = first;
    loop {
        match wake.recv_timeout(wait) {
            Ok(()) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => std::thread::sleep(wait),
        }
        check();
        wait = every;
    }
}

/// Where the releases are asked about and fetched from: GitHub, or the local server of a test.
pub struct Source {
    /// the newest release, as GitHub answers it
    pub latest: String,
    /// the folder of the downloads: `<download>/<tag>/daimo-<level>.zip`
    pub download: String,
}

impl Source {
    pub fn github() -> Self {
        Self { latest: LATEST.into(), download: "https://github.com/TieBeTie/daimo/releases/download".into() }
    }

    fn zip(&self, tag: &str, level: &str) -> String {
        format!("{}/{tag}/{}", self.download, spawn::names::zip(level))
    }
}

/// A release of the list of «Обновления»: its tag and the day it was published (YYYY-MM-DD).
#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
    pub tag: String,
    pub day: String,
}

#[derive(Deserialize)]
struct ListedRelease {
    tag_name: String,
    #[serde(default)]
    published_at: String,
}

/// The releases of `url` (the list of GitHub), `per_page` of them, newest first; a tag that is no version (the release
/// of the models) is left out.
pub fn releases(url: &str, per_page: u64, timeout: std::time::Duration) -> Result<Vec<Listed>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(timeout)).build().into();
    let answer = models::web::get_by(&agent, &format!("{url}?per_page={per_page}"))?
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("{url}: {e}"))?
        .into_body()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let all: Vec<ListedRelease> = serde_json::from_str(&answer).map_err(|e| e.to_string())?;
    let mut listed: Vec<Listed> = all
        .into_iter()
        .filter(|r| r.tag_name.strip_prefix('v').and_then(numbers).is_some_and(|v| v.len() == 3))
        .map(|r| Listed { day: r.published_at.get(..10).unwrap_or_default().to_string(), tag: r.tag_name })
        .collect();
    listed.sort_by_key(|r| std::cmp::Reverse(numbers(&r.tag)));
    Ok(listed)
}

/// The list of the releases, asked once for the session (and again after the refresh of «Обновления»).
#[derive(Default)]
pub struct Releases(std::sync::Mutex<Option<Vec<Listed>>>);

impl Releases {
    /// The list kept, or `load` asked for it now and kept when it answered.
    pub fn get(&self, load: impl FnOnce() -> Result<Vec<Listed>, String>) -> Result<Vec<Listed>, String> {
        if let Some(list) = self.0.lock().unwrap().clone() {
            return Ok(list);
        }
        let list = load()?;
        *self.0.lock().unwrap() = Some(list.clone());
        Ok(list)
    }

    /// The list kept now, without asking.
    pub fn kept(&self) -> Vec<Listed> {
        self.0.lock().unwrap().clone().unwrap_or_default()
    }

    pub fn clear(&self) {
        *self.0.lock().unwrap() = None;
    }
}

/// The releases of this session (Daimo's own list).
pub static RELEASES: std::sync::LazyLock<Releases> = std::sync::LazyLock::new(Releases::default);

/// The list of GitHub of the releases of Daimo.
pub const LIST: &str = "https://api.github.com/repos/TieBeTie/daimo/releases";

/// The list asked in the background once (config update_releases: per_page, timeout_s): the window opening «Обновления»
/// does not wait for GitHub. A failure is kept as the status of the check.
pub fn load_releases(per_page: u64, timeout_s: f64) {
    if !RELEASES.kept().is_empty() {
        return;
    }
    std::thread::spawn(move || {
        if let Err(e) = RELEASES.get(|| releases(LIST, per_page, std::time::Duration::from_secs_f64(timeout_s))) {
            crate::log::say_log("update", &format!("the list of releases: {e}"));
        }
    });
}

static LIST_CFG: std::sync::OnceLock<(u64, f64)> = std::sync::OnceLock::new();

/// The page size and the timeout of the list (config update_releases), once at the start.
pub fn configure_list(per_page: u64, timeout_s: f64) {
    let _ = LIST_CFG.set((per_page, timeout_s));
}

/// The list asked in the background with the config's page size and timeout, once for the session.
pub fn load_list() {
    let (per_page, timeout_s) = LIST_CFG.get().copied().unwrap_or((10, 10.0));
    load_releases(per_page, timeout_s);
}

/// When the background check runs (config update_first_s, update_every_s): the first wait after the start, then the
/// wait between checks, at least ten minutes.
pub fn schedule(cfg: &serde_json::Value) -> (std::time::Duration, std::time::Duration) {
    let standard: serde_json::Value = serde_json::from_str(crate::config::STANDARD).unwrap_or_default();
    let secs = |key: &str| cfg[key].as_f64().or_else(|| standard[key].as_f64()).unwrap_or_default().max(0.0);
    (std::time::Duration::from_secs_f64(secs("update_first_s")), std::time::Duration::from_secs_f64(secs("update_every_s").max(600.0)))
}

/// What goes on now, for the silent update: a turn of the model, a command, the video card busy (Live, a load of the
/// models), and how long nothing has been said by the person or by Daimo.
#[derive(Debug, Clone, Copy)]
pub struct Moment {
    pub turn: bool,
    pub command: bool,
    pub gpu: bool,
    pub quiet_for: std::time::Duration,
}

/// Whether a ready update is applied now (config silent_update, update_idle_s): only when it is silent, and only in a
/// quiet moment. Otherwise the next start takes it.
pub fn apply_now(silent: bool, ready: bool, m: &Moment, idle: std::time::Duration) -> bool {
    silent && ready && !m.turn && !m.command && !m.gpu && m.quiet_for >= idle
}

/// The restart into the new version: a hidden PowerShell waits for the process `pid` (this Daimo) to end, then runs
/// the launcher (`daimo-setup --launch`), which starts the newest ready version and removes the old folder.
pub fn restart_command(program: &Path, pid: u32) -> std::process::Command {
    let script = format!("Wait-Process -Id {pid} -Timeout 60 -ErrorAction SilentlyContinue; & $env:DAIMO_LAUNCHER --launch");
    let mut c = spawn::command("powershell");
    c.args(["-NoProfile", "-Command", &script]).env("DAIMO_LAUNCHER", spawn::names::launcher_in(program));
    c
}

/// The newest version beside the running one that is unpacked and ready, as a tag ("v0.1.12").
fn newest_staged(program: &Path, running: &str) -> Option<String> {
    fs::read_dir(program).ok()?.flatten()
        .filter_map(|e| e.file_name().to_str()?.strip_prefix("app-").map(|v| format!("v{v}")))
        .filter(|tag| staged(program, tag, running))
        .max_by_key(|tag| numbers(tag))
}

/// The one way an update is applied, the confirmed one (the menu row, «да») and the silent one alike: when this Daimo
/// is installed and a version newer than `running` is unpacked and ready beside it (`Daimo\app-<version>`), the
/// restart that waits for this process `pid` and runs the launcher of the program folder. None otherwise.
pub fn restart_into(exe: &Path, tag: &str, running: &str, pid: u32) -> Option<std::process::Command> {
    let (program, _) = installed(exe)?;
    staged(&program, tag, running).then(|| restart_command(&program, pid))
}

/// Whether a version newer than `running` is unpacked and ready beside it (daimo-setup --stage).
pub fn staged(program: &Path, tag: &str, running: &str) -> bool {
    newer(running, tag) && program.join(format!("app-{}", tag.trim_start_matches('v'))).join("ready").is_file()
}

/// The program folder and its build, when this Daimo was installed by the installer (bin\daimo-core.exe, with
/// level.txt written by the release and daimo-setup.exe kept beside); None for one run from its sources.
pub fn installed(exe: &Path) -> Option<(PathBuf, String)> {
    let version = exe.parent()?.parent()?;
    let level = std::fs::read_to_string(version.join("level.txt")).ok()?.trim().to_string();
    // versions side by side (setup versions.rs): the launcher lies in the program folder above app-<version>
    let in_versions = version.file_name().is_some_and(|n| n.to_string_lossy().starts_with("app-"));
    let program = if in_versions { version.parent()? } else { version };
    (!level.is_empty() && spawn::names::launcher_in(&program).is_file()).then(|| (program.to_path_buf(), level))
}

/// Where the zip of a release waits until it is applied.
pub fn zip_path(dir: &Path, tag: &str, level: &str) -> PathBuf {
    dir.join(format!("daimo-{tag}-{level}.zip"))
}

fn file_size(path: &Path) -> io::Result<Option<u64>> {
    match fs::symlink_metadata(path) {
        Ok(info) if info.is_file() => Ok(Some(info.len())),
        Ok(_) => Err(io::Error::other(format!("{} is not a regular file", path.display()))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn remove_file(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

impl Archive {
    fn complete(&self, path: &Path) -> io::Result<bool> {
        if file_size(path)? != Some(self.size) {
            return Ok(false);
        }
        match &self.sha256 {
            Some(hash) => Ok(models::sha256_of(path)? == *hash),
            None => Ok(true),
        }
    }
}

fn request(url: &str, offset: u64, total: u64) -> Result<(ureq::Body, u64), String> {
    let mut req = models::web::get(url)?.header("Accept-Encoding", "identity");
    if offset > 0 {
        req = req.header("Range", format!("bytes={offset}-"));
    }
    match req.call() {
        Ok(res) if res.status() == 200 => Ok((res.into_body(), 0)),
        Ok(res) if offset > 0 && res.status() == 206 => {
            let expected = format!("bytes {offset}-{}/{total}", total - 1);
            if res.headers().get("Content-Range").and_then(|value| value.to_str().ok()) == Some(expected.as_str()) {
                Ok((res.into_body(), offset))
            } else {
                request(url, 0, total)
            }
        }
        Err(ureq::Error::StatusCode(416)) if offset > 0 => request(url, 0, total),
        Ok(res) => Err(format!("{url}: unexpected HTTP {}", res.status())),
        Err(error) => Err(format!("{url}: {error}")),
    }
}

/// The bytes of `url` from `offset` into `part`; `got` is told how many of `total` are there as they come.
fn transfer(url: &str, part: &Path, offset: u64, total: u64, got: &dyn Fn(u64)) -> Result<u64, String> {
    let (body, start) = request(url, offset, total)?;
    let write = |error: io::Error| format!("{}: {error}", part.display());
    let mut file = OpenOptions::new().create(true).write(true).truncate(start == 0).append(start != 0)
        .open(part).map_err(write)?;
    let mut reader = body.into_reader().take((total - start).saturating_add(1));
    let (mut buf, mut done) = (vec![0u8; 64 * 1024], start);
    loop {
        let n = reader.read(&mut buf).map_err(write)?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(write)?;
        done += n as u64;
        got(done);
    }
    file.sync_all().map_err(write)?;
    if file.metadata().map_err(write)?.len() < total {
        return Err(format!("{}: incomplete download, will resume", part.display()));
    }
    Ok(start)
}

/// Keeps an interrupted transfer as a .part file and promotes it only once the whole archive is verified.
fn fetch(url: &str, dst: &Path, archive: &Archive, got: &dyn Fn(u64)) -> Result<(), String> {
    let fs_error = |error: io::Error| format!("{}: {error}", dst.display());
    let part = dst.with_extension("part");
    if archive.complete(dst).map_err(fs_error)? {
        remove_file(&part).map_err(fs_error)?;
        return Ok(());
    }
    remove_file(dst).map_err(fs_error)?;

    let size = file_size(&part).map_err(fs_error)?.unwrap_or(0);
    if size == archive.size && archive.sha256.is_some() && archive.complete(&part).map_err(fs_error)? {
        return fs::rename(&part, dst).map_err(fs_error);
    }
    let offset = if size < archive.size && archive.sha256.is_some() { size } else { 0 };
    let start = transfer(url, &part, offset, archive.size, got)?;
    let mut complete = archive.complete(&part).map_err(fs_error)?;
    if !complete && start > 0 {
        // The asset may have been replaced under the same tag. Try once with a clean prefix.
        remove_file(&part).map_err(fs_error)?;
        transfer(url, &part, 0, archive.size, got)?;
        complete = archive.complete(&part).map_err(fs_error)?;
    }
    if !complete {
        remove_file(&part).map_err(fs_error)?;
        return Err(format!("{}: archive size or SHA-256 differs from GitHub", dst.display()));
    }
    fs::rename(&part, dst).map_err(fs_error)
}

/// Deletes only recognized downloads through this version for this processor build.
fn cleanup_downloads(dir: &Path, tag: &str, level: &str, used: bool) -> io::Result<()> {
    let Some(current) = numbers(tag) else { return Ok(()) };
    let files = match fs::read_dir(dir) {
        Ok(files) => files,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let suffix = format!("-{level}");
    for entry in files {
        let entry = entry?;
        if !entry.file_type()?.is_file() { continue }
        let name = entry.file_name();
        let Some((stem, "zip" | "part")) = name.to_str().and_then(|name| name.rsplit_once('.')) else { continue };
        let Some(version) = stem.strip_prefix("daimo-v").and_then(|s| s.strip_suffix(&suffix)).and_then(numbers) else { continue };
        if version.len() == 3 && (version < current || used && version == current) {
            remove_file(&entry.path())?;
        }
    }
    Ok(())
}

/// Puts the launcher a release carries (Daimo\bin\daimo-setup.exe of its zip) in place of the one in the program folder:
/// the installers of the first versions know no --stage. Whether the zip had one.
pub fn launcher_from_zip(zip: &Path, root: &Path) -> Result<bool, String> {
    let tmp = root.join(".launcher-new");
    clean_launcher(root)?;
    fs::create_dir(&tmp).map_err(|e| e.to_string())?;
    let result = extract_launcher(zip, root, &tmp);
    let cleaned = clean_launcher(root);
    result.and_then(|copied| cleaned.map(|()| copied))
}

fn clean_launcher(root: &Path) -> Result<(), String> {
    let path = root.join(".launcher-new");
    match fs::remove_dir_all(&path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

fn extract_launcher(zip: &Path, root: &Path, tmp: &Path) -> Result<bool, String> {
    let tar = Path::new(&std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())).join("System32").join("tar.exe");
    let mut c = spawn::command(tar);
    c.arg("-x").arg("-f").arg(zip).arg("-C").arg(&tmp).arg(format!("{}/bin/{}", spawn::names::FOLDER, spawn::names::LAUNCHER));
    let _ = c.status();
    let new = tmp.join(spawn::names::FOLDER).join("bin").join(spawn::names::LAUNCHER);
    let had = new.is_file();
    if had {
        std::fs::copy(&new, root.join(spawn::names::LAUNCHER)).map_err(|e| format!("launcher: {e}"))?;
    }
    Ok(had)
}

/// Unpacks a fetched release beside the running version through the launcher (`daimo-setup --stage`): the next start
/// is the new version, nothing is asked and nothing stops.
pub fn stage(root: &Path, zip: &Path, tag: &str) -> Result<(), String> {
    launcher_from_zip(zip, root)?;
    let mut c = spawn::command(root.join(spawn::names::LAUNCHER));
    c.arg("--stage").arg(zip).arg(tag);
    let out = c.output().map_err(|e| format!("the launcher did not start: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

fn latest(url: &str) -> Result<Release, String> {
    let answer = models::web::get(url)?
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("{url}: {e}"))?
        .into_body()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    Release::parse(&answer)
}

/// The newest release fetched into `download_dir`, its `.part` continued from where an earlier run stopped (Range),
/// kept only with the size and the SHA-256 of the release. The tag and the zip of a newer release not unpacked yet;
/// None when there is none (or it is unpacked already).
pub fn fetch_newer(source: &Source, program: &Path, level: &str, download_dir: &Path, running: &str, on: &dyn Fn(Status)) -> Result<Option<(String, PathBuf)>, String> {
    on(Status::Checking);
    fs::create_dir_all(download_dir).map_err(|error| error.to_string())?;
    let lock = File::options().create(true).truncate(false).read(true).write(true)
        .open(download_dir.join(".lock")).map_err(|error| error.to_string())?;
    lock.try_lock().map_err(|error| format!("update cache lock: {error}"))?;
    clean_launcher(program)?;

    let release = latest(&source.latest)?;
    let tag = &release.tag_name;
    let used = !newer(running, tag) || staged(program, tag, running);
    if let Err(error) = cleanup_downloads(download_dir, tag, level, used) {
        crate::log::say_log("update", &format!("could not clear old downloads: {error}"));
    }
    if used {
        return Ok(None);
    }
    let archive = release.archive(level)?;
    let zip = zip_path(download_dir, tag, level);
    let total = archive.size.max(1);
    let began = std::time::Instant::now();
    let got = |done: u64| {
        let per_s = (done as f64 / began.elapsed().as_secs_f64().max(0.001)) as u64;
        on(Status::Downloading { tag: tag.clone(), percent: (done.min(total) * 100 / total) as u8, done, total: archive.size, per_s })
    };
    fetch(&source.zip(tag, level), &zip, &archive, &got)?;
    crate::log::say_log("update", &format!("{tag} downloaded for {level}"));
    Ok(Some((tag.clone(), zip)))
}

/// The background check: a newer release fetched and unpacked beside the running one. The tag of a newer version ready
/// for the next start (unpacked now or before), None when there is none.
pub fn check(program: &Path, level: &str, download_dir: &Path, running: &str) -> Result<Option<String>, String> {
    let Some((tag, zip)) = fetch_newer(&Source::github(), program, level, download_dir, running, &report)? else {
        return Ok(newest_staged(program, running));
    };
    stage(program, &zip, &tag)?;
    crate::log::say_log("update", &format!("{tag} ready: the next start uses it"));
    Ok(Some(tag))
}

/// The file of the installed versions in the state folder: each version with the day it first started.
fn versions_file(state: &Path) -> PathBuf {
    state.join("versions.json")
}

fn recorded(state: &Path) -> Vec<(String, String)> {
    fs::read_to_string(versions_file(state)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Writes the running version down with `day` (YYYY-MM-DD) the first time it starts; a version written before stays.
pub fn record_version(state: &Path, version: &str, day: &str) {
    let mut all = recorded(state);
    if all.iter().any(|(v, _)| v == version) {
        return;
    }
    all.push((version.into(), day.into()));
    let written = fs::create_dir_all(state).and_then(|_| fs::write(versions_file(state), serde_json::to_string(&all)?));
    if let Err(e) = written {
        crate::log::say_log("update", &format!("the versions file: {e}"));
    }
}

/// One installed version in the history of «Обновления».
#[derive(Debug, Clone, PartialEq)]
pub struct Installed {
    pub version: String,
    /// the day it first started, in the words of the locale (update.date); None for a version from before the history
    pub day: Option<String>,
    /// what changed in it (whatsnew.<version>), empty when the locale has no line
    pub line: String,
}

/// The installed versions, newest first: the ones written down, and the versions of the whatsnew lines without a day.
pub fn history(state: &Path, locale: &str) -> Vec<Installed> {
    let s = crate::locale::strings(locale);
    let format = s.t("update.date");
    let mut all: Vec<Installed> = recorded(state)
        .into_iter()
        .map(|(version, day)| {
            let day = chrono::NaiveDate::parse_from_str(&day, "%Y-%m-%d").map(|d| d.format(&format).to_string()).unwrap_or(day);
            Installed { line: s.t(&format!("whatsnew.{version}")), version, day: Some(day) }
        })
        .collect();
    for (version, line) in s.with_prefix("whatsnew.") {
        if !all.iter().any(|v| v.version == version) {
            all.push(Installed { version, day: None, line });
        }
    }
    all.retain(|v| numbers(&v.version).is_some());
    for v in &mut all {
        if v.line == format!("whatsnew.{}", v.version) {
            v.line.clear();
        }
    }
    all.sort_by_key(|v| std::cmp::Reverse(numbers(&v.version)));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_launcher_of_a_release_replaces_the_old_one_before_it_unpacks_the_rest() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("src").join("Daimo");
        std::fs::create_dir_all(src.join("bin")).unwrap();
        // in bin, not beside bin: the installer of 0.1.3–0.1.6 unpacks a release over the program while it runs as
        // Tutor\tutor-setup.exe, and a zip writing that file would fail its whole update
        std::fs::write(src.join("bin").join("daimo-setup.exe"), "new launcher").unwrap();
        std::fs::write(src.join("bin").join("daimo-core.exe"), "core").unwrap();
        let zip = d.path().join("r.zip");
        let tar = Path::new(&std::env::var("SystemRoot").unwrap()).join("System32").join("tar.exe");
        assert!(spawn::command(tar).args(["-a", "-c", "-f"]).arg(&zip).arg("-C").arg(d.path().join("src")).arg("Daimo").status().unwrap().success());
        let root = d.path().join("program");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("daimo-setup.exe"), "old launcher, no --stage").unwrap();
        assert!(launcher_from_zip(&zip, &root).unwrap());
        assert_eq!(std::fs::read_to_string(root.join("daimo-setup.exe")).unwrap(), "new launcher");
        assert!(!root.join("bin").exists(), "only the launcher, the rest is unpacked beside by it");
        assert!(!root.join(".launcher-new").exists());
        std::fs::remove_file(root.join("daimo-setup.exe")).unwrap();
        std::fs::create_dir(root.join("daimo-setup.exe")).unwrap();
        assert!(launcher_from_zip(&zip, &root).is_err(), "the replacement cannot overwrite a directory");
        assert!(!root.join(".launcher-new").exists(), "failed replacements also clean up their staging files");
    }

    #[test]
    fn a_release_is_newer_only_by_its_numbers() {
        assert!(newer("0.1.2", "v0.1.3"));
        assert!(newer("0.1.9", "v0.1.10"), "numbers, not letters: 10 is after 9");
        assert!(newer("0.1.3", "v0.2.0"));
        assert!(!newer("0.1.3", "v0.1.3"));
        assert!(!newer("0.1.3", "v0.1.2"), "an older release is never taken");
        assert!(!newer("0.1.3", "models-v1"), "the release of the models is not a version");
    }

    #[test]
    fn the_tag_and_the_zip_of_ones_own_build() {
        let release = Release::parse(r#"{"tag_name":"v0.1.4","assets":[{"name":"daimo-x86-64-v3.zip","size":42}]}"#).unwrap();
        assert_eq!(release.tag_name, "v0.1.4");
        assert_eq!(release.archive("x86-64-v3").unwrap().size, 42);
        assert!(release.archive("x86-64").is_err());
        assert!(Release::parse(r#"{"tag_name":"v0.1.4/../bad","assets":[]}"#).is_err());
        assert_eq!(Source::github().zip("v0.1.4", "x86-64-v3"), "https://github.com/TieBeTie/daimo/releases/download/v0.1.4/daimo-x86-64-v3.zip");
    }

    #[test]
    fn only_an_installed_daimo_updates_itself() {
        let d = tempfile::tempdir().unwrap();
        let program = d.path().join("Daimo");
        std::fs::create_dir_all(program.join("bin")).unwrap();
        let exe = program.join("bin").join("daimo-core.exe");
        assert_eq!(installed(&exe), None, "run from the sources: no level.txt, no installer beside");
        std::fs::write(program.join("level.txt"), "x86-64-v3\n").unwrap();
        assert_eq!(installed(&exe), None, "no installer beside to apply it");
        std::fs::write(program.join("daimo-setup.exe"), "").unwrap();
        assert_eq!(installed(&exe), Some((program.clone(), "x86-64-v3".into())));
        assert_eq!(zip_path(d.path(), "v0.1.4", "x86-64-v3"), d.path().join("daimo-v0.1.4-x86-64-v3.zip"));
    }

    #[test]
    fn a_version_beside_others_updates_through_the_launcher_of_the_program_folder() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("Daimo");
        let version = root.join("app-0.1.7");
        std::fs::create_dir_all(version.join("bin")).unwrap();
        std::fs::write(version.join("level.txt"), "x86-64").unwrap();
        std::fs::write(root.join("daimo-setup.exe"), "").unwrap();
        assert_eq!(installed(&version.join("bin").join("daimo-core.exe")), Some((root.clone(), "x86-64".into())), "the launcher is in the program folder, above the version");
    }
}


#[cfg(test)]
mod download_tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::{TcpListener, TcpStream};

    fn serve(replies: Vec<&'static str>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let thread = std::thread::spawn(move || {
            replies.into_iter().map(|reply| {
                let (mut stream, _) = listener.accept().unwrap();
                let request = headers(&stream);
                stream.write_all(reply.as_bytes()).unwrap();
                request
            }).collect()
        });
        (url, thread)
    }

    fn headers(stream: &TcpStream) -> String {
        let mut reader = BufReader::new(stream);
        let mut all = String::new();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                break;
            }
            all.push_str(&line);
        }
        all.to_ascii_lowercase()
    }

    fn archive() -> Archive {
        Archive { size: 6, sha256: Some("bef57ec7f53a6d40beb640a780a639c83bc29ac8a9816f1fc6c5c6dcd93c4721".into()) }
    }

    const SUFFIX: &str = "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 3-5/6\r\nContent-Length: 3\r\nConnection: close\r\n\r\ndef";
    const WHOLE: &str = "HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nabcdef";

    #[test]
    fn a_restarted_download_requests_only_the_missing_bytes() {
        let d = tempfile::tempdir().unwrap();
        let zip = d.path().join("release.zip");
        let part = zip.with_extension("part");
        let cut = "HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nabc";
        let (url, first) = serve(vec![cut]);
        assert!(fetch(&url, &zip, &archive(), &|_| {}).is_err());
        first.join().unwrap();
        assert_eq!(std::fs::read(&part).unwrap(), b"abc");
        assert!(!zip.exists());
        let (url, second) = serve(vec![SUFFIX]);
        fetch(&url, &zip, &archive(), &|_| {}).unwrap();
        assert!(second.join().unwrap()[0].contains("range: bytes=3-"));
        assert_eq!(std::fs::read(&zip).unwrap(), b"abcdef");
        assert!(!part.exists());
    }

    #[test]
    fn an_origin_ignoring_range_returns_a_whole_archive_without_appending() {
        let d = tempfile::tempdir().unwrap();
        let zip = d.path().join("release.zip");
        std::fs::write(zip.with_extension("part"), b"abc").unwrap();
        let (url, requests) = serve(vec![WHOLE]);
        fetch(&url, &zip, &archive(), &|_| {}).unwrap();
        assert!(requests.join().unwrap()[0].contains("range: bytes=3-"));
        assert_eq!(std::fs::read(&zip).unwrap(), b"abcdef");
    }

    #[test]
    fn a_bad_old_prefix_restarts_the_same_release_and_checks_its_digest() {
        let d = tempfile::tempdir().unwrap();
        let zip = d.path().join("release.zip");
        std::fs::write(zip.with_extension("part"), b"bad").unwrap();
        let (url, requests) = serve(vec![SUFFIX, WHOLE]);
        fetch(&url, &zip, &archive(), &|_| {}).unwrap();
        let requests = requests.join().unwrap();
        assert!(requests[0].contains("range: bytes=3-"));
        assert!(!requests[1].contains("range:"));
        assert_eq!(std::fs::read(&zip).unwrap(), b"abcdef");
    }

    #[test]
    fn a_new_tag_starts_at_zero_and_a_complete_archive_is_kept_for_staging_retry() {
        let d = tempfile::tempdir().unwrap();
        let level = "x86-64";
        let old = zip_path(d.path(), "v0.1.10", level).with_extension("part");
        let new = zip_path(d.path(), "v0.1.11", level);
        std::fs::write(&old, b"abc").unwrap();
        cleanup_downloads(d.path(), "v0.1.11", level, false).unwrap();
        assert!(!old.exists());

        let (url, requests) = serve(vec![WHOLE]);
        fetch(&url, &new, &archive(), &|_| {}).unwrap();
        assert!(!requests.join().unwrap()[0].contains("range:"));
        fetch("this should never be requested", &new, &archive(), &|_| {}).unwrap();
        assert_eq!(std::fs::read(&new).unwrap(), b"abcdef");
    }

    #[test]
    fn only_obsolete_archives_for_this_build_are_cleaned() {
        let d = tempfile::tempdir().unwrap();
        let level = "x86-64-v3";
        let old = zip_path(d.path(), "v0.1.10", level);
        let current = zip_path(d.path(), "v0.1.11", level);
        let keep = [
            zip_path(d.path(), "v0.1.12", level).with_extension("part"),
            zip_path(d.path(), "v0.1.09", "x86-64").with_extension("part"),
            d.path().join("personal.part"),
        ];
        for path in [old.clone(), old.with_extension("part"), current.clone()].iter().chain(&keep) {
            std::fs::write(path, "").unwrap();
        }
        cleanup_downloads(d.path(), "v0.1.11", level, false).unwrap();
        assert!(!old.exists() && !old.with_extension("part").exists());
        assert!(current.exists() && keep.iter().all(|p| p.exists()));
        cleanup_downloads(d.path(), "v0.1.11", level, true).unwrap();
        assert!(!current.exists() && keep.iter().all(|p| p.exists()));
    }
}

#[cfg(test)]
mod start_tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    /// A local server that answers each connection with the next reply and keeps the request lines it was sent.
    fn serve(replies: Vec<String>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let thread = std::thread::spawn(move || {
            replies.into_iter().map(|reply| {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut all = String::new();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                    all.push_str(&line);
                }
                stream.write_all(reply.as_bytes()).unwrap();
                all.to_ascii_lowercase()
            }).collect()
        });
        (url, thread)
    }

    const DIGEST: &str = "bef57ec7f53a6d40beb640a780a639c83bc29ac8a9816f1fc6c5c6dcd93c4721"; // sha256("abcdef")

    fn release() -> String {
        let body = format!(r#"{{"tag_name":"v9.0.0","assets":[{{"name":"daimo-x86-64.zip","size":6,"digest":"sha256:{DIGEST}"}}]}}"#);
        format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
    }

    /// The first start fetches at once and is closed in the middle; the next start goes on with the same .part from
    /// where it stopped (Range), and the archive is kept only with the size and the SHA-256 of the release.
    #[test]
    fn the_next_start_goes_on_with_the_same_part_from_where_it_stopped() {
        let d = tempfile::tempdir().unwrap();
        let (program, dir) = (d.path().join("Daimo"), d.path().join("update"));
        std::fs::create_dir_all(&program).unwrap();
        let cut = "HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nabc".to_string();
        let (url, first) = serve(vec![release(), cut]);
        let source = Source { latest: format!("{url}/latest"), download: format!("{url}/download") };
        assert!(fetch_newer(&source, &program, "x86-64", &dir, "0.1.11", &|_| {}).is_err(), "closed in the middle");
        let asked = first.join().unwrap();
        assert!(asked[1].starts_with("get /download/v9.0.0/daimo-x86-64.zip"), "{asked:?}");
        let zip = zip_path(&dir, "v9.0.0", "x86-64");
        assert_eq!(std::fs::read(zip.with_extension("part")).unwrap(), b"abc");

        let rest = "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 3-5/6\r\nContent-Length: 3\r\nConnection: close\r\n\r\ndef".to_string();
        let (url, second) = serve(vec![release(), rest]);
        let source = Source { latest: format!("{url}/latest"), download: format!("{url}/download") };
        let got = fetch_newer(&source, &program, "x86-64", &dir, "0.1.11", &|_| {}).unwrap();
        assert_eq!(got, Some(("v9.0.0".to_string(), zip.clone())));
        assert!(second.join().unwrap()[1].contains("range: bytes=3-"), "only the missing bytes");
        assert_eq!(std::fs::read(&zip).unwrap(), b"abcdef");
        assert!(!zip.with_extension("part").exists());
    }

    /// A check reports where it stands as it goes: asked, then the share of the download of a newer release, so the
    /// row «Проверить обновления» can say it.
    #[test]
    fn a_check_reports_the_share_of_its_download() {
        let d = tempfile::tempdir().unwrap();
        let (program, dir) = (d.path().join("Daimo"), d.path().join("update"));
        std::fs::create_dir_all(&program).unwrap();
        let whole = "HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nabcdef".to_string();
        let (url, _asked) = serve(vec![release(), whole]);
        let source = Source { latest: format!("{url}/latest"), download: format!("{url}/download") };
        let seen = std::cell::RefCell::new(Vec::new());
        fetch_newer(&source, &program, "x86-64", &dir, "0.1.11", &|s| seen.borrow_mut().push(s)).unwrap();
        let seen = seen.into_inner();
        assert_eq!(seen.first(), Some(&Status::Checking));
        assert!(matches!(seen.last(), Some(Status::Downloading { tag, percent: 100, done: 6, total: 6, .. }) if tag == "v9.0.0"), "{seen:?}");
    }

    /// The versions of «Обновления» come from the list of the releases (per_page of config update_releases), newest
    /// first, with the day each was published; a tag that is no version (the release of the models) is left out, and the
    /// list is asked once for the session.
    #[test]
    fn the_releases_are_listed_newest_first_and_asked_once() {
        let body = r#"[{"tag_name":"v0.1.12","published_at":"2026-11-27T09:00:00Z"},{"tag_name":"models-v1","published_at":"2026-11-01T00:00:00Z"},
            {"tag_name":"v0.1.13","published_at":"2026-11-28T10:30:00Z"}]"#;
        let reply = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        let (url, asked) = serve(vec![reply]);
        let source = Source { latest: format!("{url}/latest"), download: format!("{url}/download") };
        let cache = Releases::default();
        let list = cache.get(|| releases(&format!("{url}/releases"), 7, std::time::Duration::from_secs(5))).unwrap();
        assert_eq!(list, vec![Listed { tag: "v0.1.13".into(), day: "2026-11-28".into() }, Listed { tag: "v0.1.12".into(), day: "2026-11-27".into() }]);
        assert!(asked.join().unwrap()[0].starts_with("get /releases?per_page=7"), "the page size of the config");
        let again = cache.get(|| Err("not asked again".into())).unwrap();
        assert_eq!(again.len(), 2, "the answer is kept for the session");
        cache.clear();
        assert!(cache.get(|| Err("asked again after the refresh".into())).is_err());
        let _ = source;
    }

    /// The words of the row say where a check stands, in the language of the interface; a ready version restarts by
    /// itself when the silent update is on.
    #[test]
    fn the_words_of_a_check_say_where_it_stands() {
        let words = |s: Status, silent: bool, lang: &str| s.words(silent, lang);
        assert_eq!(words(Status::Idle, false, "ru"), "");
        assert_eq!(words(Status::Checking, false, "ru"), "Проверяется…");
        assert_eq!(words(Status::Latest, false, "ru"), "Установлена последняя версия");
        let mb = 1024 * 1024;
        let going = Status::Downloading { tag: "v0.1.13".into(), percent: 42, done: 63 * mb, total: 150 * mb, per_s: 5 * mb / 2 };
        assert_eq!(words(going.clone(), false, "ru"), "Загружается 0.1.13 · 42 % · 63,0 из 150,0 МБ · 2,5 МБ/с");
        assert_eq!(going.words(false, "en"), "Downloading 0.1.13 · 42 % · 63.0 of 150.0 MB · 2.5 MB/s");
        assert_eq!(words(Status::Ready("v0.1.13".into()), true, "ru"), "Готово, перезапуск…");
        assert_eq!(words(Status::Ready("v0.1.13".into()), false, "ru"), "Версия 0.1.13 готова, она начнётся со следующего запуска");
        assert_eq!(words(Status::Failed("no network".into()), false, "ru"), "Не удалось проверить: no network");
        assert_eq!(words(Status::Latest, false, "en"), "The latest version is installed");
    }

    /// The check asked for in the window runs at once, by the same loop as the one by the clock, and the next one by
    /// the clock waits its whole time again.
    #[test]
    fn a_check_asked_for_runs_at_once_on_the_same_loop() {
        let (wake, woken) = std::sync::mpsc::channel();
        let (done, checks) = std::sync::mpsc::channel();
        std::thread::spawn(move || run(std::time::Duration::ZERO, std::time::Duration::from_secs(3600), woken, move || { let _ = done.send(()); }));
        let wait = std::time::Duration::from_secs(5);
        checks.recv_timeout(wait).expect("the first check at the start");
        assert!(checks.recv_timeout(std::time::Duration::from_millis(200)).is_err(), "the next waits for its hour");
        wake.send(()).unwrap();
        checks.recv_timeout(wait).expect("asked for: at once");
    }

    /// A version as new as this one is not fetched; a newer one already unpacked and ready is told without a download.
    #[test]
    fn nothing_newer_is_nothing_and_a_ready_one_is_told_at_once() {
        let d = tempfile::tempdir().unwrap();
        let (program, dir) = (d.path().join("Daimo"), d.path().join("update"));
        std::fs::create_dir_all(program.join("app-9.0.0")).unwrap();
        let (url, asked) = serve(vec![release()]);
        let source = Source { latest: format!("{url}/latest"), download: format!("{url}/download") };
        assert_eq!(fetch_newer(&source, &program, "x86-64", &dir, "9.0.0", &|_| {}).unwrap(), None);
        assert_eq!(asked.join().unwrap().len(), 1, "no download");
        std::fs::write(program.join("app-9.0.0").join("ready"), "").unwrap();
        assert_eq!(staged(&program, "v9.0.0", "0.1.11"), true);
        assert_eq!(staged(&program, "v9.0.0", "9.0.0"), false, "the running one is not an update");
        assert_eq!(newest_staged(&program, "0.1.11").as_deref(), Some("v9.0.0"), "told without asking GitHub");
    }

    /// The check runs as Daimo starts (config update_first_s is 0), then every update_every_s.
    #[test]
    fn the_first_check_is_at_the_start() {
        let standard: serde_json::Value = serde_json::from_str(crate::config::STANDARD).unwrap();
        let (first, every) = schedule(&standard);
        assert_eq!(first, std::time::Duration::ZERO);
        assert_eq!(every.as_secs_f64(), standard["update_every_s"].as_f64().unwrap());
        // hourly (2026-12-01): a tester waited a day for a fix already released
        assert_eq!(every, std::time::Duration::from_secs(3600));
    }

    /// The silent update: applied when nothing goes on for `update_idle_s`, never in a turn, a command, Live or a load.
    #[test]
    fn a_silent_update_waits_for_a_quiet_moment() {
        let idle = std::time::Duration::from_secs(120);
        let quiet = Moment { turn: false, command: false, gpu: false, quiet_for: idle };
        assert!(apply_now(true, true, &quiet, idle));
        assert!(!apply_now(false, true, &quiet, idle), "off: the question and the menu row, as before");
        assert!(!apply_now(true, false, &quiet, idle), "nothing ready");
        for busy in [Moment { turn: true, ..quiet }, Moment { command: true, ..quiet }, Moment { gpu: true, ..quiet },
                     Moment { quiet_for: idle / 2, ..quiet }] {
            assert!(!apply_now(true, true, &busy, idle), "{busy:?}");
        }
    }

    /// Daimo ends, and a hidden PowerShell waits for its process to end, then runs the launcher, which starts the newest
    /// ready version and removes the old folder (daimo-setup --launch).
    #[test]
    fn the_restart_waits_for_this_process_then_runs_the_launcher() {
        let c = restart_command(Path::new("C:/P/Daimo"), 4242);
        assert!(c.get_program().to_string_lossy().to_lowercase().contains("powershell"));
        let script: Vec<String> = c.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert!(script.iter().any(|a| a.contains("Wait-Process -Id 4242") && a.contains("--launch")), "{script:?}");
        let env: Vec<_> = c.get_envs().filter_map(|(k, v)| Some((k.to_string_lossy().into_owned(), v?.to_string_lossy().into_owned()))).collect();
        assert!(env.contains(&("DAIMO_LAUNCHER".into(), Path::new("C:/P/Daimo").join("daimo-setup.exe").display().to_string())), "{env:?}");
    }
}

#[cfg(test)]
mod history_tests {
    use super::*;

    /// Each version is written down with its day when it first starts; the history is newest first, each with the line
    /// of what changed in it (whatsnew.<version>), and the versions from before the history have no day.
    #[test]
    // recorded versions far above any whatsnew key, so the test does not break when the next release adds its key
    fn the_installed_versions_newest_first_with_their_day_and_line() {
        let d = tempfile::tempdir().unwrap();
        record_version(d.path(), "9.0.0", "2026-11-28");
        record_version(d.path(), "9.0.0", "2026-11-29");
        record_version(d.path(), "9.0.1", "2026-12-01");
        let h = history(d.path(), "ru");
        assert_eq!((h[0].version.as_str(), h[0].day.as_deref()), ("9.0.1", Some("01.12.2026")));
        assert_eq!((h[1].version.as_str(), h[1].day.as_deref()), ("9.0.0", Some("28.11.2026")), "the first day it started");
        let old = h.iter().find(|v| v.version == "0.1.9").expect("a version of the whatsnew keys");
        assert_eq!(old.day, None);
        assert_eq!(old.line, crate::locale::strings("ru").t("whatsnew.0.1.9"));
        let numbers: Vec<Vec<u64>> = h.iter().map(|v| super::numbers(&v.version).unwrap()).collect();
        assert!(numbers.windows(2).all(|w| w[0] > w[1]), "newest first, once each: {numbers:?}");
        assert_eq!(history(d.path(), "en").iter().find(|v| v.version == "9.0.0").unwrap().day.as_deref(), Some("2026-11-28"));
    }
}

#[cfg(test)]
mod apply_tests {
    use super::*;

    /// The menu row «Обновить Daimo до …» and the silent update take one path: in the layout of versions side by side
    /// (`Tutor\app-<version>`), the version fetched and unpacked beside is started by the launcher of the program
    /// folder after this Daimo ends.
    #[test]
    fn the_confirmed_and_the_silent_update_restart_into_the_version_beside() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("Daimo");
        let running = root.join("app-0.1.11");
        std::fs::create_dir_all(running.join("bin")).unwrap();
        std::fs::write(running.join("level.txt"), "x86-64").unwrap();
        std::fs::write(root.join("daimo-setup.exe"), "").unwrap();
        let exe = running.join("bin").join("daimo-core.exe");
        assert!(restart_into(&exe, "v0.1.12", "0.1.11", 7).is_none(), "nothing unpacked beside yet");
        std::fs::create_dir_all(root.join("app-0.1.12")).unwrap();
        std::fs::write(root.join("app-0.1.12").join("ready"), "").unwrap();
        let c = restart_into(&exe, "v0.1.12", "0.1.11", 7).expect("the version beside is ready");
        let launcher: Vec<String> = c.get_envs().filter_map(|(k, v)| (k == "DAIMO_LAUNCHER").then(|| v.map(|v| v.to_string_lossy().into_owned())).flatten()).collect();
        assert_eq!(launcher, [root.join("daimo-setup.exe").display().to_string()], "the launcher of the program folder, not of a version");
        assert!(restart_into(&d.path().join("src/bin/daimo-core.exe"), "v0.1.12", "0.1.11", 7).is_none(), "run from the sources: no update");
    }
}
