//! Persistent setup steps, decisions and diagnostics.

use std::collections::BTreeMap;
use std::path::Path;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    #[default]
    Share,
    Microphone,
    Editor,
    Obsidian,
    Pdf,
    Browser,
    Glossary,
    Done,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Progress {
    pub step: Step,
    pub checking: bool,
    pub paused: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Choice {
    Text,
    Numbers,
    No,
    Yes,
    Skip,
}

impl Progress {
    pub fn load(path: &Path) -> std::io::Result<Self> {
        match std::fs::read(path) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    pub fn save(self, path: &Path) -> std::io::Result<()> {
        save(path, &serde_json::to_vec(&self)?)
    }

    pub fn advance(self, choice: Choice) -> Option<Self> {
        use {Choice::*, Step::*};
        let step = match (self.step, self.checking, choice) {
            (Share, false, Text | Numbers | No | Skip) => Microphone,
            (Done, _, _) | (Share, _, _) | (_, _, Text | Numbers) => return None,
            (_, false, Yes) => return Some(Self { checking: true, ..self }),
            (Microphone, _, _) => Editor,
            (Editor, _, _) => Obsidian,
            (Obsidian, _, _) => Pdf,
            (Pdf, _, _) => Browser,
            (Browser, _, _) => Glossary,
            (Glossary, _, _) => Done,
        };
        Some(Self { step, checking: false, ..self })
    }
}

/// Whether «Мастер» opens at the start: a kept queue resumes at its own step unless it is done or the person went to
/// the assistant; without a queue, only a computer that never finished it. Sending journals does not reopen it: they
/// go as numbers until the person answers (author, 2026-11-28).
pub fn due(kept: Option<Progress>, finished_before: bool) -> bool {
    match kept {
        Some(progress) => progress.step != Step::Done && !progress.paused,
        None => !finished_before,
    }
}

pub fn save(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

impl Step {
    pub fn key(self) -> &'static str {
        match self {
            Self::Share => "share",
            Self::Microphone => "microphone",
            Self::Editor => "editor",
            Self::Obsidian => "obsidian",
            Self::Pdf => "pdf",
            Self::Browser => "browser",
            Self::Glossary => "glossary",
            Self::Done => "done",
        }
    }
}

/// What a step's answer records: the person's yes or no, except the browser, whose yes counts only when the extension
/// spoke (extension::is_proven); a yes without it is a failure the journal must show.
pub fn check_outcome(step: Step, choice: Choice, extension_proven: bool) -> Option<Outcome> {
    match choice {
        Choice::Yes if step == Step::Browser && !extension_proven => Some(Outcome::Failed),
        Choice::Yes => Some(Outcome::Ok),
        Choice::No => Some(Outcome::Failed),
        _ => None,
    }
}

pub fn sample(workspace: &Path, extensions: &[&str]) -> Option<std::path::PathBuf> {
    std::fs::read_dir(workspace).ok()?.flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str())
            .is_some_and(|ext| extensions.iter().any(|expected| ext.eq_ignore_ascii_case(expected))))
        .min()
}

/// The note «Мастер» opens in Obsidian, and whether the vault was made for it now.
#[derive(Debug, PartialEq, Eq)]
pub struct VaultNote {
    /// obsidian://open with the full path of the note: Obsidian finds the vault that holds it
    pub uri: String,
    /// the notes folder became a vault or was listed in obsidian.json just now: an Obsidian open since its start does
    /// not know it yet
    pub made: bool,
}

/// The notes folder as a vault for the check of Obsidian: `.obsidian` made when missing, a note `name` with `text`
/// written when the folder has none, and the vault listed in Obsidian's own list (`obsidian_json`), so that the link
/// finds it. A tester's Daimo made the folder only, Obsidian never opened it and the step asked again and again
/// (2026-11-26).
pub fn vault_note(workspace: &Path, obsidian_json: &Path, name: &str, text: &str) -> std::io::Result<VaultNote> {
    let mut made = !workspace.join(".obsidian").is_dir();
    std::fs::create_dir_all(workspace.join(".obsidian"))?;
    let note = match sample(workspace, &["md"]) {
        Some(note) => note,
        None => {
            let note = workspace.join(name);
            save(&note, text.as_bytes())?;
            note
        }
    };
    let known = std::fs::read_to_string(obsidian_json).ok();
    let listed = crate::plugins::with_vault(known.as_deref(), workspace);
    if known.as_deref() != Some(listed.as_str()) {
        save(obsidian_json, listed.as_bytes())?;
        made = true;
    }
    Ok(VaultNote { uri: format!("obsidian://open?path={}", urlencoding::encode(&note.to_string_lossy())), made })
}

/// How a check of a skill ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// worked at once: the question need not be asked of the next person
    Ok,
    /// worked after Daimo changed something
    Fixed,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub skill: String,
    pub outcome: Outcome,
    pub note: String,
}

/// The counts of one skill, or of all of them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Counts {
    pub ok: u32,
    pub fixed: u32,
    pub failed: u32,
}

impl Counts {
    fn add(&mut self, o: Outcome) {
        match o {
            Outcome::Ok => self.ok += 1,
            Outcome::Fixed => self.fixed += 1,
            Outcome::Failed => self.failed += 1,
        }
    }
}

/// `cursor | fixed | the window moved left`: the skill, how it ended, and a note (may be missing).
pub fn parse(value: &str) -> Result<Check, String> {
    let mut parts = value.splitn(3, '|').map(str::trim);
    let skill = parts.next().unwrap_or("").to_lowercase();
    let outcome = match parts.next().unwrap_or("").to_lowercase().as_str() {
        "ok" => Outcome::Ok,
        "fixed" => Outcome::Fixed,
        "failed" => Outcome::Failed,
        other => return Err(format!("check: expected ok, fixed or failed, got «{other}»")),
    };
    if skill.is_empty() {
        return Err("check: the skill is missing".into());
    }
    Ok(Check { skill, outcome, note: parts.next().unwrap_or("").to_string() })
}

/// Adds the check to the counts kept in `file` (by skill, and "all"), and returns the counts of its skill and of all.
pub fn count(file: &Path, c: &Check) -> (Counts, Counts) {
    let mut by: BTreeMap<String, Counts> = std::fs::read_to_string(file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    by.entry(c.skill.clone()).or_default().add(c.outcome);
    by.entry("all".into()).or_default().add(c.outcome);
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(file, serde_json::to_string_pretty(&by).unwrap_or_default());
    (by[&c.skill], by["all"])
}

/// True the first time only: the note of the first start is due, and it is marked shown in `dir` (memory/welcome).
pub fn hello_once(dir: &Path) -> bool {
    let mark = dir.join("hello.txt");
    if mark.exists() {
        return false;
    }
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(&mark, chrono::Local::now().to_rfc3339());
    true
}

/// The version Daimo ran before, once, when this one is new (an update came): its short note by the clock is due. The
/// first install writes its version and is no update; it is read before the greeting marks itself shown. `dir` is memory/welcome, shared by all versions.
pub fn updated_once(dir: &Path, version: &str) -> Option<String> {
    let mark = dir.join("version.txt");
    let before = std::fs::read_to_string(&mark).ok().map(|v| v.trim().to_string());
    if before.as_deref() == Some(version) {
        return None;
    }
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(&mark, version);
    match before {
        Some(b) if !b.is_empty() => Some(b),
        // no version kept: a first install (no greeting yet), or a version older than this note that greeted already
        _ => dir.join("hello.txt").exists().then(String::new),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The step of the browser counts as passed only when the extension spoke, not on the person's yes: a tester's
    /// step was passed on 27.11 and the extension never spoke for five days (2026-12-01).
    #[test]
    fn the_browser_step_passes_only_when_the_extension_spoke() {
        assert_eq!(check_outcome(Step::Browser, Choice::Yes, false), Some(Outcome::Failed));
        assert_eq!(check_outcome(Step::Browser, Choice::Yes, true), Some(Outcome::Ok));
        assert_eq!(check_outcome(Step::Editor, Choice::Yes, false), Some(Outcome::Ok), "the other steps take the person's word");
        assert_eq!(check_outcome(Step::Editor, Choice::No, true), Some(Outcome::Failed));
        assert_eq!(check_outcome(Step::Browser, Choice::Skip, true), None);
    }

    #[test]
    fn going_to_the_assistant_preserves_the_pending_question_across_a_restart() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("progress.json");
        let state = Progress::default();
        assert!(state.advance(Choice::Yes).is_none());
        let state = state.advance(Choice::Text).unwrap().advance(Choice::Yes).unwrap();
        let paused = Progress { paused: true, ..state };
        paused.save(&path).unwrap();
        let resumed = Progress { paused: false, ..Progress::load(&path).unwrap() };
        assert_eq!(resumed, state);
        assert_eq!(resumed.advance(Choice::Skip).unwrap().step, Step::Editor);
        assert!(resumed.advance(Choice::Text).is_none());
    }

    /// A tester's day had «Мастер» start over five times (0.1.9). The queue resumes at its step after a restart, an
    /// offer or the feedback, and it never reopens once done or left for the assistant.
    #[test]
    fn a_restart_resumes_the_same_step_and_never_starts_over() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("progress.json");
        let at_obsidian = Progress { step: Step::Obsidian, checking: true, paused: false };
        at_obsidian.save(&path).unwrap();
        let kept = Progress::load(&path).unwrap();
        assert!(due(Some(kept), true), "an unfinished queue opens again");
        assert_eq!(kept.step, Step::Obsidian, "at its own step, not at the greeting");
        assert!(!due(Some(Progress { step: Step::Done, ..kept }), false));
        assert!(!due(Some(Progress { paused: true, ..kept }), false), "left for the assistant: not by itself");
        assert!(!due(None, true), "finished in an older version: not again");
        assert!(due(None, false), "a new computer");
    }

    #[test]
    fn a_folder_that_is_no_vault_becomes_one_known_to_obsidian_and_its_note_opens() {
        let d = tempfile::tempdir().unwrap();
        let (notes, json) = (d.path().join("Notes"), d.path().join("obsidian/obsidian.json"));
        std::fs::create_dir_all(&notes).unwrap();
        let first = vault_note(&notes, &json, "Daimo.md", "# Daimo").unwrap();
        assert!(first.made);
        assert!(notes.join(".obsidian").is_dir());
        assert_eq!(std::fs::read_to_string(notes.join("Daimo.md")).unwrap(), "# Daimo");
        let listed: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&json).unwrap()).unwrap();
        let paths: Vec<&str> = listed["vaults"].as_object().unwrap().values().filter_map(|v| v["path"].as_str()).collect();
        assert_eq!(paths, [notes.display().to_string().as_str()], "Obsidian's list knows the vault");
        let path = notes.join("Daimo.md").display().to_string();
        assert_eq!(first.uri, format!("obsidian://open?path={}", urlencoding::encode(&path)));
        let again = vault_note(&notes, &json, "Daimo.md", "# Daimo").unwrap();
        assert!(!again.made, "a known vault is nothing new");
        assert_eq!(again.uri, first.uri);
    }

    /// A check the person answers «Нет» is recorded failed and the queue goes on: no step asks again.
    #[test]
    fn a_failed_check_moves_on_and_never_loops() {
        let checking = Progress { step: Step::Obsidian, checking: true, paused: false };
        let next = checking.advance(Choice::No).unwrap();
        assert_eq!((next.step, next.checking), (Step::Pdf, false));
        let d = tempfile::tempdir().unwrap();
        let (skill, _) = count(&d.path().join("counts.json"), &Check { skill: "obsidian".into(), outcome: Outcome::Failed, note: String::new() });
        assert_eq!(skill.failed, 1);
    }

    #[test]
    fn a_check_is_its_skill_its_outcome_and_a_note() {
        assert_eq!(
            parse("Cursor | fixed | the window moved left").unwrap(),
            Check { skill: "cursor".into(), outcome: Outcome::Fixed, note: "the window moved left".into() }
        );
        assert_eq!(parse("pdf | OK").unwrap().note, "", "the note may be missing");
        assert!(parse("pdf | maybe").is_err());
        assert!(parse(" | ok").is_err());
    }

    /// The note of the first start («Daimo живёт здесь») is shown once on this computer, never again.
    #[test]
    fn the_note_of_the_first_start_is_shown_once() {
        let d = tempfile::tempdir().unwrap();
        assert!(hello_once(d.path()));
        assert!(!hello_once(d.path()), "never again, after a restart too");
    }

    #[test]
    fn a_new_version_is_noted_once_and_the_first_install_is_not_an_update() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(updated_once(d.path(), "0.1.9"), None, "the first install greets, it is no update");
        assert_eq!(updated_once(d.path(), "0.1.9"), None, "the same version again");
        assert_eq!(updated_once(d.path(), "0.1.10").as_deref(), Some("0.1.9"), "a new version: noted, from which");
        assert_eq!(updated_once(d.path(), "0.1.10"), None, "once only");
        let older = tempfile::tempdir().unwrap();
        std::fs::write(older.path().join("hello.txt"), "").unwrap();
        assert_eq!(updated_once(older.path(), "0.1.9").as_deref(), Some(""), "greeted before, no version kept: a version older than the note itself");
    }

    #[test]
    fn the_counts_grow_by_skill_and_in_all_and_survive_a_restart() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("welcome").join("counts.json");
        count(&file, &parse("editor | ok").unwrap());
        count(&file, &parse("pdf | failed | no PDF in the folder").unwrap());
        let (skill, all) = count(&file, &parse("editor | fixed").unwrap());
        assert_eq!(skill, Counts { ok: 1, fixed: 1, failed: 0 });
        assert_eq!(all, Counts { ok: 1, fixed: 1, failed: 1 });
    }

    #[test]
    fn a_setup_step_has_to_be_closed_before_the_next_starts() {
        let before = Progress::default().advance(Choice::Skip).unwrap();
        let checking = before.advance(Choice::Yes).unwrap();
        assert_eq!(checking.step, Step::Microphone);
        assert!(checking.checking);
        assert_eq!(checking.advance(Choice::Yes).unwrap().step, Step::Editor);
        assert_eq!(checking.advance(Choice::No).unwrap().step, Step::Editor);
        assert!(!checking.advance(Choice::Skip).unwrap().checking);
    }
}
