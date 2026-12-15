//! A mode as a folder: `mode.json`, the prompt of the mode and its blocks. The built-in modes and the user's own
//! (the folder `modes` of the state folder) are read by the same code, so a user adds a mode without a build.
//!
//! A block is a piece of prompt put in front of my phrase on a schedule counted in tokens of the conversation, like
//! a `for` loop: first at `from` (0: at once, below 0: that many tokens before the compaction), then every `every`
//! tokens (null: once). The tokens are those the platform reports for the last turn (`Ev::Usage`), so a compaction,
//! which makes the conversation shorter, starts the count over by itself.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer};

/// The locales a title of a mode must have: those of the interface (trayui/locale).
pub const LOCALES: [&str; 2] = ["ru", "en"];

/// A key that must be written, null allowed: serde fills a missing `Option` with None on its own, a silent default.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    Option::deserialize(d)
}

/// One block of a mode: its file in the folder of the mode and when it goes in.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Block {
    pub file: String,
    /// the token of the conversation of the first insertion; below 0, counted back from the compaction
    pub from: i64,
    /// the tokens between two insertions; null: once
    #[serde(deserialize_with = "present")]
    pub every: Option<u64>,
}

/// `mode.json`: every key written, none unknown.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModeFile {
    /// the name in the menu, one per locale of [`LOCALES`]
    pub title: BTreeMap<String, String>,
    /// the built-in mode whose prompt comes first ("assistant"), null: the prompt of the mode alone
    #[serde(deserialize_with = "present")]
    pub base: Option<String>,
    /// the file of the prompt of the mode, in its folder
    pub prompt: String,
    pub blocks: Vec<Block>,
    /// the tools of Daimo the mode keeps whatever the switches (config mode_tools)
    pub tools: Vec<String>,
    /// while the Live window is in front, a phrase goes to this mode, and it is put aside when Live closes
    pub live_window: bool,
    /// the mode keeps the GPU busy: recognition stays on the CPU
    pub gpu_busy: bool,
    /// a phrase naming a step of a scenario brings the file step-N.txt of the folder
    pub steps: bool,
}

/// A mode read and checked: its id is the name of its folder.
#[derive(Debug, Clone, PartialEq)]
pub struct Mode {
    pub id: String,
    pub dir: PathBuf,
    pub file: ModeFile,
}

/// The note in front of my phrase while Live listens, in the folder of the live mode.
pub const LIVE_READY: &str = "live-ready.txt";
/// The note with which the live mode gives a phrase that is not about the video back to the mode before it.
pub const HANDBACK: &str = "handback.txt";

fn step_file(n: u8) -> String {
    format!("step-{n}.txt")
}

/// A file name of a mode: in its folder, no path of its own.
fn plain(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\']) && !name.contains("..")
}

/// The mode of the folder `dir`, checked: `builtin` are the ids a mode may take as its base and may not take as its own.
pub fn read(dir: &Path, builtin: &[&str]) -> Result<Mode, String> {
    let id = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if builtin.contains(&id.as_str()) {
        return Err(format!("mode {id} ({}): {id} is the id of a built-in mode", dir.display()));
    }
    read_at(dir, &id, "mode.json", builtin)
}

/// The mode `id` described by the file `json` of `dir`, its files in `dir`; its base one of `bases`.
fn read_at(dir: &Path, id: &str, json: &str, bases: &[&str]) -> Result<Mode, String> {
    let fail = |why: String| format!("mode {id} ({}): {why}", dir.display());
    let text = std::fs::read_to_string(dir.join(json)).map_err(|e| fail(format!("{json}: {e}")))?;
    let file: ModeFile = serde_json::from_str(&text).map_err(|e| fail(format!("{json}: {e}")))?;
    let builtin = bases;
    if let Some(locale) = LOCALES.iter().find(|l| !file.title.get(**l).is_some_and(|t| !t.trim().is_empty())) {
        return Err(fail(format!("title has no {locale}")));
    }
    if let Some(base) = file.base.as_deref().filter(|b| !builtin.contains(b)) {
        return Err(fail(format!("base {base} is not a built-in mode ({})", builtin.join(", "))));
    }
    if let Some(b) = file.blocks.iter().find(|b| b.every == Some(0)) {
        return Err(fail(format!("block {}: every is 0 tokens", b.file)));
    }
    let live = file.live_window.then_some([LIVE_READY, HANDBACK]).into_iter().flatten().map(String::from);
    let steps = file.steps.then(|| step_file(1));
    let named = std::iter::once(file.prompt.clone()).chain(file.blocks.iter().map(|b| b.file.clone())).chain(live).chain(steps);
    for name in &named.collect::<Vec<_>>() {
        if !plain(name) {
            return Err(fail(format!("{name} is not a file of the folder of the mode")));
        }
        if !dir.join(name).is_file() {
            return Err(fail(format!("{name} is not in the folder")));
        }
    }
    Ok(Mode { id: id.to_string(), dir: dir.to_path_buf(), file })
}

/// Every folder of `dir` as a mode, in the order of their names; a folder that is not a valid mode is an error of its
/// own and the others still load. No folder `dir`: no modes.
pub fn read_all(dir: &Path, builtin: &[&str]) -> Vec<Result<Mode, String>> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut folders: Vec<PathBuf> = entries.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_dir()).collect();
    folders.sort();
    folders.iter().map(|f| read(f, builtin)).collect()
}

/// The modes of the program, in the order of the menu: Ассистент, Кодер, Сократ, Настройщик.
pub const BUILTIN: [&str; 4] = ["assistant", "coder", "tutor", "welcome"];

/// All modes: the built-in ones, then the user's of each folder of modes.
#[derive(Debug, Clone, Default)]
pub struct Modes {
    pub list: Vec<Mode>,
    /// the user's folders of modes, in the order of `mode_dirs`: the first is where a new mode is written
    pub dirs: Vec<PathBuf>,
    /// the user's folders that are not valid modes, each with why: the menu names them, the others still work
    pub errors: Vec<String>,
}

impl Modes {
    /// The built-in modes of `prompts` (`<id>.json` beside `<id>.txt`), then the user's of `dirs`. A broken built-in
    /// mode is a broken program: an error. A broken user mode is left out and named in `errors`.
    pub fn load(prompts: &Path, dirs: &[PathBuf]) -> Result<Self, String> {
        let mut modes = Self { dirs: dirs.to_vec(), ..Self::default() };
        for id in BUILTIN {
            modes.list.push(read_at(prompts, id, &format!("{id}.json"), &[])?);
        }
        for result in dirs.iter().flat_map(|d| read_all(d, &BUILTIN)) {
            match result {
                // covered by the mode of an earlier folder: the person's own over the catalog's
                Ok(m) if modes.get(&m.id).is_some() => {}
                Ok(m) => modes.list.push(m),
                Err(e) => modes.errors.push(e),
            }
        }
        Ok(modes)
    }

    pub fn get(&self, id: &str) -> Option<&Mode> {
        self.list.iter().find(|m| m.id == id)
    }

    pub fn ids(&self) -> Vec<String> {
        self.list.iter().map(|m| m.id.clone()).collect()
    }

    /// The prompt of the mode `id`, `{modes}` in it the folder where a new mode is written.
    pub fn prompt_of(&self, id: &str, prompts: &Path) -> Result<String, String> {
        let mode = self.get(id).ok_or_else(|| format!("no mode {id}"))?;
        let text = mode.prompt(prompts).map_err(|e| format!("prompt of {id}: {e}"))?;
        let own = self.dirs.first().map_or_else(|| "(no folder of modes in mode_dirs)".to_string(), |d| d.display().to_string());
        Ok(text.replace("{modes}", &own))
    }

    /// The mode a phrase goes to while the Live window is in front.
    pub fn live(&self) -> Option<&Mode> {
        self.list.iter().find(|m| m.file.live_window)
    }
}

impl Mode {
    /// The name of the mode in the menu, in `locale` (or English).
    pub fn title(&self, locale: &str) -> &str {
        self.file.title.get(locale).or_else(|| self.file.title.get("en")).map(String::as_str).unwrap_or(&self.id)
    }

    /// The prompt of the mode: the prompt of its base first (`prompts`, the built-in folder), then its own, each with
    /// its `{include:FILE}` read in its own folder.
    pub fn prompt(&self, prompts: &Path) -> std::io::Result<String> {
        let own = self.text(&self.file.prompt)?;
        Ok(match &self.file.base {
            Some(base) => {
                let text = std::fs::read_to_string(prompts.join(format!("{base}.txt")))?;
                format!("{}\n\n{own}", brain::prompt::include(text.trim_end(), prompts))
            }
            None => own,
        })
    }

    /// A note of the mode ([`LIVE_READY`], [`HANDBACK`]).
    pub fn note(&self, name: &str) -> std::io::Result<String> {
        self.text(name)
    }

    /// Step `n` of the scenario of a mode of steps (`step-N.txt`).
    pub fn step(&self, n: u8) -> std::io::Result<String> {
        self.text(&step_file(n))
    }

    /// The text of block `b`, its includes read.
    pub fn block(&self, b: &Block) -> std::io::Result<String> {
        self.text(&b.file)
    }

    /// A file of the folder of the mode, its includes read in the same folder (a file read at each use: a prompt
    /// edited while Daimo runs goes in at its next insertion).
    fn text(&self, name: &str) -> std::io::Result<String> {
        let text = std::fs::read_to_string(self.dir.join(name))?;
        Ok(brain::prompt::include(text.trim(), &self.dir))
    }
}

/// Which blocks are due, and when each went in last.
#[derive(Debug, Default, Clone)]
pub struct Schedule {
    /// per block, the tokens of the conversation at its last insertion
    last: Vec<Option<u64>>,
    /// the tokens of the conversation at the last phrase
    tokens: Option<u64>,
}

impl Schedule {
    /// The indices of the blocks due now, at `tokens` of the conversation with the compaction at `compact`; those are
    /// marked as put in.
    pub fn due(&mut self, blocks: &[Block], tokens: u64, compact: u64) -> Vec<usize> {
        self.last.resize(blocks.len(), None);
        // a conversation shorter than at the last phrase was compacted: every block counts from the start again
        if self.tokens.is_some_and(|t| tokens < t) {
            self.last.iter_mut().for_each(|l| *l = None);
        }
        self.tokens = Some(tokens);
        let mut due = Vec::new();
        for (i, b) in blocks.iter().enumerate() {
            let last = self.last[i];
            let start = if b.from >= 0 { b.from.unsigned_abs() } else { compact.saturating_sub(b.from.unsigned_abs()) };
            let now = match last {
                None => tokens >= start,
                Some(l) => b.every.is_some_and(|e| tokens >= l + e),
            };
            if now {
                due.push(i);
                self.last[i] = Some(tokens);
            }
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUILTIN: [&str; 4] = ["assistant", "coder", "tutor", "welcome"];

    fn block(from: i64, every: Option<u64>) -> Block {
        Block { file: "b.txt".into(), from, every }
    }

    fn english() -> serde_json::Value {
        serde_json::json!({
            "title": {"ru": "Английский", "en": "English"},
            "base": "assistant",
            "prompt": "prompt.txt",
            "blocks": [{"file": "style.txt", "from": 15000, "every": 30000}],
            "tools": [],
            "live_window": false,
            "gpu_busy": false,
            "steps": false
        })
    }

    /// A folder `id` in `root` with `json` as mode.json and the files it names.
    fn folder(root: &Path, id: &str, json: &serde_json::Value, files: &[&str]) -> PathBuf {
        let dir = root.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("mode.json"), json.to_string()).unwrap();
        for f in files {
            std::fs::write(dir.join(f), "text").unwrap();
        }
        dir
    }

    #[test]
    fn a_block_from_zero_goes_in_at_the_first_phrase_and_then_each_step() {
        let blocks = [block(0, Some(1000))];
        let mut s = Schedule::default();
        assert_eq!(s.due(&blocks, 0, 300_000), [0], "before any usage is known the count is 0");
        assert!(s.due(&blocks, 999, 300_000).is_empty());
        assert_eq!(s.due(&blocks, 1000, 300_000), [0]);
        assert!(s.due(&blocks, 1500, 300_000).is_empty(), "the step counts from the last insertion");
        assert_eq!(s.due(&blocks, 2100, 300_000), [0]);
    }

    #[test]
    fn a_block_with_no_step_goes_in_once() {
        let blocks = [block(500, None)];
        let mut s = Schedule::default();
        assert!(s.due(&blocks, 100, 300_000).is_empty(), "not before its first token");
        assert_eq!(s.due(&blocks, 600, 300_000), [0]);
        assert!(s.due(&blocks, 90_000, 300_000).is_empty());
    }

    #[test]
    fn a_negative_start_counts_back_from_the_compaction() {
        let blocks = [block(-20_000, None)];
        let mut s = Schedule::default();
        assert!(s.due(&blocks, 279_999, 300_000).is_empty());
        assert_eq!(s.due(&blocks, 280_000, 300_000), [0]);
        assert!(s.due(&blocks, 290_000, 300_000).is_empty());
    }

    #[test]
    fn a_compaction_that_shortens_the_conversation_starts_the_count_over() {
        let blocks = [block(0, None), block(10_000, Some(50_000))];
        let mut s = Schedule::default();
        assert_eq!(s.due(&blocks, 0, 300_000), [0]);
        assert_eq!(s.due(&blocks, 12_000, 300_000), [1]);
        // the platform compacted: the context is smaller than at the last insertions
        assert_eq!(s.due(&blocks, 4_000, 300_000), [0], "the rules of the start go in again, the step block waits for its token");
        assert_eq!(s.due(&blocks, 11_000, 300_000), [1]);
    }

    #[test]
    fn several_blocks_due_together_come_in_their_order() {
        let blocks = [block(0, None), block(0, Some(10))];
        assert_eq!(Schedule::default().due(&blocks, 0, 300_000), [0, 1]);
    }

    #[test]
    fn a_valid_folder_is_a_mode_named_by_the_folder() {
        let d = tempfile::tempdir().unwrap();
        let dir = folder(d.path(), "english", &english(), &["prompt.txt", "style.txt"]);
        let mode = read(&dir, &BUILTIN).unwrap();
        assert_eq!(mode.id, "english");
        assert_eq!(mode.file.base.as_deref(), Some("assistant"));
        assert_eq!(mode.file.blocks, [Block { file: "style.txt".into(), from: 15000, every: Some(30000) }]);
    }

    #[test]
    fn a_missing_key_is_an_error_not_a_default() {
        let d = tempfile::tempdir().unwrap();
        for key in ["title", "base", "prompt", "blocks", "tools", "live_window", "gpu_busy", "steps"] {
            let mut json = english();
            json.as_object_mut().unwrap().remove(key);
            let dir = folder(d.path(), &format!("no-{key}"), &json, &["prompt.txt", "style.txt"]);
            let err = read(&dir, &BUILTIN).unwrap_err();
            assert!(err.contains(key), "{key}: {err}");
        }
        let mut json = english();
        json["blocks"][0].as_object_mut().unwrap().remove("every");
        let dir = folder(d.path(), "no-every", &json, &["prompt.txt", "style.txt"]);
        assert!(read(&dir, &BUILTIN).unwrap_err().contains("every"), "null must be written, not left out");
    }

    #[test]
    fn an_unknown_key_is_an_error() {
        let d = tempfile::tempdir().unwrap();
        let mut json = english();
        json["reminder_every"] = 3.into();
        let dir = folder(d.path(), "extra", &json, &["prompt.txt", "style.txt"]);
        assert!(read(&dir, &BUILTIN).unwrap_err().contains("reminder_every"));
        let mut json = english();
        json["blocks"][0]["to"] = 5.into();
        let dir = folder(d.path(), "extra-block", &json, &["prompt.txt", "style.txt"]);
        assert!(read(&dir, &BUILTIN).unwrap_err().contains("to"));
    }

    #[test]
    fn a_file_named_by_the_mode_must_be_in_its_folder() {
        let d = tempfile::tempdir().unwrap();
        let dir = folder(d.path(), "no-style", &english(), &["prompt.txt"]);
        assert!(read(&dir, &BUILTIN).unwrap_err().contains("style.txt"), "a block file that is not there");
        let dir = folder(d.path(), "no-prompt", &english(), &["style.txt"]);
        assert!(read(&dir, &BUILTIN).unwrap_err().contains("prompt.txt"));
        let mut json = english();
        json["blocks"][0]["file"] = "../secret.txt".into();
        let dir = folder(d.path(), "outside", &json, &["prompt.txt"]);
        assert!(read(&dir, &BUILTIN).unwrap_err().contains("../secret.txt"), "no path out of the folder");
    }

    #[test]
    fn the_title_has_every_locale() {
        let d = tempfile::tempdir().unwrap();
        let mut json = english();
        json["title"].as_object_mut().unwrap().remove("en");
        let dir = folder(d.path(), "ru-only", &json, &["prompt.txt", "style.txt"]);
        assert!(read(&dir, &BUILTIN).unwrap_err().contains("en"));
    }

    #[test]
    fn the_base_is_a_builtin_mode_and_the_id_is_not_one() {
        let d = tempfile::tempdir().unwrap();
        let mut json = english();
        json["base"] = "director".into();
        let dir = folder(d.path(), "on-director", &json, &["prompt.txt", "style.txt"]);
        assert!(read(&dir, &BUILTIN).unwrap_err().contains("director"));
        let mut json = english();
        json["base"] = serde_json::Value::Null;
        let dir = folder(d.path(), "assistant", &json, &["prompt.txt", "style.txt"]);
        assert!(read(&dir, &BUILTIN).unwrap_err().contains("assistant"), "a user mode may not take the id of a built-in one");
    }

    #[test]
    fn a_step_of_zero_tokens_is_an_error() {
        let d = tempfile::tempdir().unwrap();
        let mut json = english();
        json["blocks"][0]["every"] = 0.into();
        let dir = folder(d.path(), "zero", &json, &["prompt.txt", "style.txt"]);
        assert!(read(&dir, &BUILTIN).unwrap_err().contains("every"), "every 0 would put the block in at each phrase");
    }

    /// A built-in folder of prompts with `ids`, each with its json, prompt and reminder block.
    fn builtin(root: &Path, ids: &[&str]) -> PathBuf {
        let prompts = root.join("prompts");
        std::fs::create_dir_all(&prompts).unwrap();
        for id in ids {
            let json = serde_json::json!({
                "title": {"ru": format!("ру-{id}"), "en": format!("en-{id}")}, "base": null, "prompt": format!("{id}.txt"),
                "blocks": [{"file": format!("{id}-reminder.txt"), "from": 0, "every": 40000}],
                "tools": [], "live_window": false, "gpu_busy": false, "steps": false
            });
            std::fs::write(prompts.join(format!("{id}.json")), json.to_string()).unwrap();
            std::fs::write(prompts.join(format!("{id}.txt")), format!("PROMPT {id}\n{{include:shared.txt}}")).unwrap();
            std::fs::write(prompts.join(format!("{id}-reminder.txt")), format!("REMIND {id}")).unwrap();
        }
        std::fs::write(prompts.join("shared.txt"), "SHARED OF PROMPTS").unwrap();
        prompts
    }

    #[test]
    fn the_builtin_modes_come_first_in_their_order_then_the_users() {
        let d = tempfile::tempdir().unwrap();
        let prompts = builtin(d.path(), &BUILTIN);
        let user = d.path().join("modes");
        folder(&user, "english", &english(), &["prompt.txt", "style.txt"]);
        let modes = Modes::load(&prompts, &[user]).unwrap();
        assert_eq!(modes.ids(), ["assistant", "coder", "tutor", "welcome", "english"]);
        assert_eq!(modes.get("tutor").unwrap().title("ru"), "ру-tutor");
        assert_eq!(modes.get("english").unwrap().title("en"), "English");
        assert!(modes.errors.is_empty());
    }

    #[test]
    fn a_broken_user_mode_is_named_and_left_out_a_broken_builtin_one_is_an_error() {
        let d = tempfile::tempdir().unwrap();
        let prompts = builtin(d.path(), &BUILTIN);
        let user = d.path().join("modes");
        let mut broken = english();
        broken["extra"] = true.into();
        folder(&user, "broken", &broken, &["prompt.txt", "style.txt"]);
        let modes = Modes::load(&prompts, &[user.clone(), d.path().join("missing")]).unwrap();
        assert_eq!(modes.ids().len(), 4, "a folder of modes that is not there adds nothing");
        assert!(modes.errors[0].contains("broken") && modes.errors[0].contains("extra"), "{:?}", modes.errors);
        std::fs::remove_file(prompts.join("coder.json")).unwrap();
        assert!(Modes::load(&prompts, &[user]).unwrap_err().contains("coder"));
    }

    #[test]
    fn a_mode_on_a_base_has_the_prompt_of_the_base_first_then_its_own() {
        let d = tempfile::tempdir().unwrap();
        let prompts = builtin(d.path(), &BUILTIN);
        let user = d.path().join("modes");
        let dir = folder(&user, "english", &english(), &["style.txt"]);
        std::fs::write(dir.join("prompt.txt"), "ENGLISH ONLY\n{include:ielts.md}").unwrap();
        std::fs::write(dir.join("ielts.md"), "BAND 9").unwrap();
        let modes = Modes::load(&prompts, &[user]).unwrap();
        let text = modes.get("english").unwrap().prompt(&prompts).unwrap();
        let base = text.find("PROMPT assistant").expect(&text);
        let own = text.find("ENGLISH ONLY").expect(&text);
        assert!(base < own, "{text}");
        assert!(text.contains("SHARED OF PROMPTS"), "the base reads its includes in the built-in folder: {text}");
        assert!(text.contains("BAND 9"), "the mode reads its includes in its own folder: {text}");
        let alone = modes.get("tutor").unwrap().prompt(&prompts).unwrap();
        assert!(alone.starts_with("PROMPT tutor") && !alone.contains("assistant"), "{alone}");
    }

    #[test]
    fn a_block_is_read_from_the_folder_of_its_mode() {
        let d = tempfile::tempdir().unwrap();
        let prompts = builtin(d.path(), &BUILTIN);
        let modes = Modes::load(&prompts, &[]).unwrap();
        let tutor = modes.get("tutor").unwrap();
        assert_eq!(tutor.block(&tutor.file.blocks[0]).unwrap(), "REMIND tutor");
    }

    #[test]
    fn the_live_mode_is_the_one_marked_for_the_live_window() {
        let d = tempfile::tempdir().unwrap();
        let prompts = builtin(d.path(), &BUILTIN);
        let user = d.path().join("modes");
        let mut director = english();
        director["live_window"] = true.into();
        folder(&user, "director", &director, &["prompt.txt", "style.txt", LIVE_READY, HANDBACK]);
        folder(&user, "english", &english(), &["prompt.txt", "style.txt"]);
        let modes = Modes::load(&prompts, &[user]).unwrap();
        assert!(modes.errors.is_empty(), "{:?}", modes.errors);
        assert_eq!(modes.live().unwrap().id, "director");
        assert!(Modes::load(&prompts, &[]).unwrap().live().is_none(), "no such mode: Live takes no phrase");
    }

    #[test]
    fn a_live_mode_has_its_note_of_live_ready_and_of_the_handback() {
        let d = tempfile::tempdir().unwrap();
        let mut director = english();
        director["live_window"] = true.into();
        let dir = folder(d.path(), "director", &director, &["prompt.txt", "style.txt", LIVE_READY]);
        assert!(read(&dir, &BUILTIN).unwrap_err().contains(HANDBACK));
        std::fs::write(dir.join(HANDBACK), "back").unwrap();
        let mode = read(&dir, &BUILTIN).unwrap();
        assert_eq!(mode.note(HANDBACK).unwrap(), "back");
    }

    /// The person's own mode stands over the catalog's of the same id: the own folder comes first, and the copy it
    /// covers is no error.
    #[test]
    fn an_own_mode_covers_the_one_of_the_catalog() {
        let d = tempfile::tempdir().unwrap();
        let prompts = builtin(d.path(), &BUILTIN);
        let (own, catalog) = (d.path().join("own"), d.path().join("voice-modes"));
        folder(&own, "english", &english(), &["prompt.txt", "style.txt"]);
        folder(&catalog, "english", &english(), &["prompt.txt", "style.txt"]);
        folder(&catalog, "demo", &english(), &["prompt.txt", "style.txt"]);
        let modes = Modes::load(&prompts, &[own.clone(), catalog.clone()]).unwrap();
        assert!(modes.errors.is_empty(), "{:?}", modes.errors);
        assert_eq!(modes.get("english").unwrap().dir, own.join("english"));
        assert_eq!(modes.get("demo").unwrap().dir, catalog.join("demo"));
    }

    #[test]
    fn a_mode_of_steps_has_its_first_step() {
        let d = tempfile::tempdir().unwrap();
        let mut demo = english();
        demo["steps"] = true.into();
        let dir = folder(d.path(), "demo", &demo, &["prompt.txt", "style.txt"]);
        assert!(read(&dir, &BUILTIN).unwrap_err().contains("step-1.txt"));
        std::fs::write(dir.join("step-1.txt"), "STEP ONE").unwrap();
        assert_eq!(read(&dir, &BUILTIN).unwrap().step(1).unwrap(), "STEP ONE");
    }

    #[test]
    fn the_modes_of_the_repository_load() {
        let voice = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice");
        let modes = Modes::load(&voice.join("prompts"), &[voice.join("modes")]).unwrap();
        assert!(modes.errors.is_empty(), "{:?}", modes.errors);
        for id in ["assistant", "coder", "tutor", "welcome", "director", "demo", "english", "english-socrates"] {
            let mode = modes.get(id).unwrap_or_else(|| panic!("{id}"));
            assert!(!mode.prompt(&voice.join("prompts")).unwrap().contains("{include:"), "{id}: every include is read");
        }
        assert_eq!(modes.live().unwrap().id, "director");
        let demo = modes.get("demo").unwrap().prompt(&voice.join("prompts")).unwrap();
        assert!(demo.contains("DEMO MODE") && demo.len() > 8000, "the demo is the assistant plus the script");
        let english = modes.get("english").unwrap().prompt(&voice.join("prompts")).unwrap();
        assert!(english.contains("ENGLISH CONVERSATION MODE") && english.contains("ASP aspect") && english.contains("Lexical resource"),
            "the English mode is the assistant, its own prompt, the codes of mistakes and the bands");
        let english = modes.prompt_of("english", &voice.join("prompts")).unwrap();
        let cards = format!("{}/english-cards.txt", voice.join("modes").display());
        assert!(english.contains(&cards), "the file of cards is in the person's folder of modes, beside the modes");
        let block = modes.get("english").unwrap().file.blocks.iter().find(|b| b.file == "cards.txt").expect("a block of cards");
        assert!(block.every.is_some(), "the cards are written again and again in a long talk");
    }

    /// His words of 2026-12-14 after the tutor rewrote the night's cards for his Anki deck: the context that makes the
    /// phrase easier to recall and the pronunciation in the answer are good, the two formats are to be joined. What
    /// he said instead stays on the back: it is the part his deck lacked.
    #[test]
    fn an_english_card_has_its_context_a_hint_and_the_pronunciation() {
        let modes = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice/modes");
        for mode in ["english", "english-socrates"] {
            let cards = std::fs::read_to_string(modes.join(mode).join("cards.txt")).unwrap();
            for part in ["enough context", "in square brackets", "pronunciation", "one line of meaning", "what I said instead", "#html:true"] {
                assert!(cards.contains(part), "{mode}: a card has {part}");
            }
            assert!(!cards.contains("#html:false"), "{mode}: the rule on the back is bold");
        }
    }

    /// The session of 2026-12-12: the reminder of English Socrates told the model to start with the answer, so it
    /// explained instead of asking. It asks, works from a methodic written from the person's notes and books, puts
    /// what was missed in its place and shows the source. The style is named in words, without a sample to copy.
    #[test]
    fn english_socrates_asks_from_a_methodic_and_shows_the_source() {
        let voice = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice");
        let dir = voice.join("modes/english-socrates");
        let reminder = std::fs::read_to_string(dir.join("reminder.txt")).unwrap();
        assert!(!reminder.contains("Start your answers with the answer"), "it fights the questions of the tutor");
        for rule in ["one small question", "methodic", "select", "never speak"] {
            assert!(reminder.contains(rule), "the reminder keeps: {rule}");
        }
        let prompt = std::fs::read_to_string(dir.join("prompt.txt")).unwrap();
        for rule in ["Before the first question", "my notes", "my books", "with Edit", "never at the end", "Let, Suppose"] {
            assert!(prompt.contains(rule), "the prompt says: {rule}");
        }
        assert!(!prompt.contains("\\mathbb"), "no sample formula in the prompt");
    }

    /// The talk of 2026-12-13: he asked four times to write it down, twice to see where it was written, once to put it
    /// where it belongs, and called a question asked a third time stupid. The page is written after almost every answer,
    /// a line or two at its place, the question stands on it before it is asked, an answer given is not asked again.
    /// The rules name no subject: they hold for any.
    #[test]
    fn english_socrates_writes_a_line_after_each_answer_and_asks_nothing_twice() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice/modes/english-socrates");
        let prompt = std::fs::read_to_string(dir.join("prompt.txt")).unwrap();
        for rule in ["what it marks as important comes first", "where I found it", "a note of its own", "its sources", "After almost every answer", "one or two lines", "never a block of text", "before you ask it", "is settled",
                     "you tell and write", "When I say simpler", "delete what it replaces", "unverified", "labelled", "notation"] {
            assert!(prompt.contains(rule), "the prompt says: {rule}");
        }
        let reminder = std::fs::read_to_string(dir.join("reminder.txt")).unwrap();
        for rule in ["after almost every answer", "one or two lines", "is settled", "unverified"] {
            assert!(reminder.contains(rule), "the reminder keeps: {rule}");
        }
        let methodic = prompt.split("The methodic.").nth(1).unwrap().split("Answer structure.").next().unwrap();
        for subject in ["attention", "cache", "token", "matrix", "tensor"] {
            assert!(!methodic.to_lowercase().contains(subject), "the rules name no subject: {subject}");
        }
        assert!(!prompt.contains("whatever its number"), "the order of his list is his: by importance, he has no time for all of it");
        assert!(reminder.split_whitespace().count() <= 170, "a reminder stays short");
    }

    /// His words of 2026-12-13 after the evening talk: a short reminder often and the long one seldom, to eat fewer
    /// tokens, the note of the concept written by his skill from the books before the questions when there is none, and
    /// the pattern asked at the end of a topic. The cards came with every phrase and held the answer back 5 to 10 s:
    /// they come seldom and are written after the answer.
    #[test]
    fn english_socrates_reminds_briefly_often_and_fully_seldom() {
        let voice = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice");
        let dir = voice.join("modes/english-socrates");
        let modes = Modes::load(&voice.join("prompts"), &[voice.join("modes")]).unwrap();
        let blocks = &modes.get("english-socrates").unwrap().file.blocks;
        let every = |file: &str| blocks.iter().find(|b| b.file == file).unwrap_or_else(|| panic!("no block {file}")).every.unwrap();
        assert!(every("brief.txt") * 4 <= every("reminder.txt"), "the brief one comes several times between two full ones");
        assert!(every("cards.txt") >= every("reminder.txt") / 2, "the cards do not come with every phrase");
        let words = |file: &str| std::fs::read_to_string(dir.join(file)).unwrap();
        let brief = words("brief.txt");
        assert!(brief.split_whitespace().count() <= 50, "brief: {}", brief.split_whitespace().count());
        for rule in ["one small question", "one or two lines", "select"] {
            assert!(brief.contains(rule), "the brief reminder keeps: {rule}");
        }
        assert!(words("reminder.txt").contains("its pattern and my reflection"), "the full reminder names the end of a topic");
        let cards = words("cards.txt");
        assert!(cards.find("Answer my phrase").is_some_and(|a| a < cards.find("write the cards").unwrap()), "the answer is not held back by the cards");
        let prompt = words("prompt.txt");
        for rule in ["no note on the concept", "note-style", "SKILL.md", "A topic ends with its pattern", "you do not correct it", "Reflection", "why I did not answer it at once", "in my words",
            // the night talk of 2026-12-13: after one refused Edit the page was written by 33 scripts; the pattern and
            // the reflection went into the plan and he asked twice for his note; the topic was called done before the
            // reflection; a derivation came as a block and he asked for questions
            "never with a script", "read it again", "the same Intuition", "Only then is the topic done", "smaller questions",
            // he asked five times in that talk (20:32 to 20:44 UTC) for one sentence and then the math
            "one sentence, then its formula on a line of its own"] {
            assert!(prompt.contains(rule), "the prompt says: {rule}");
        }
    }

    /// The setup guide writes a new mode for the person: its prompt names the folder, the first of mode_dirs.
    #[test]
    fn the_setup_guide_knows_the_folder_of_the_modes() {
        let voice = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice");
        let mine = tempfile::tempdir().unwrap();
        let modes = Modes::load(&voice.join("prompts"), &[mine.path().to_path_buf(), voice.join("modes")]).unwrap();
        let welcome = modes.prompt_of("welcome", &voice.join("prompts")).unwrap();
        assert!(welcome.contains(&mine.path().display().to_string()), "the folder of the person's modes: {welcome}");
        assert!(!welcome.contains("{modes}"));
        assert!(welcome.contains("mode.json") && welcome.contains("\"every\""), "the format of a mode");
        assert!(modes.prompt_of("nothing", &voice.join("prompts")).is_err());
    }

    #[test]
    fn a_broken_folder_does_not_stop_the_others() {
        let d = tempfile::tempdir().unwrap();
        folder(d.path(), "b-english", &english(), &["prompt.txt", "style.txt"]);
        let mut broken = english();
        broken.as_object_mut().unwrap().remove("prompt");
        folder(d.path(), "a-broken", &broken, &["prompt.txt", "style.txt"]);
        std::fs::write(d.path().join("notes.txt"), "a file, not a mode").unwrap();
        let all = read_all(d.path(), &BUILTIN);
        assert_eq!(all.len(), 2, "files beside the folders are not modes");
        assert!(all[0].as_ref().unwrap_err().contains("a-broken"), "the error names the folder");
        assert_eq!(all[1].as_ref().unwrap().id, "b-english");
        assert!(read_all(&d.path().join("none"), &BUILTIN).is_empty(), "no folder of modes: no modes");
    }
}
