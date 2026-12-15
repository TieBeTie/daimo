//! The models of Daimo's parts, one table in config.json `models`: recognition («Ухо», `ear`) and the voices that
//! read aloud («Рот», `mouth`). Each row names its engine, the code that runs it; a local one has its files on disk
//! and the cache compiled for this video card, both measured from the real files, and can be started, deleted (never
//! while it is loaded) and installed again through the manifest of the setup (voice/catalog.json, every file checked
//! by its size and SHA-256). Nothing here knows the short menu: the same rows serve the settings window.
//!
//! The rows and their files come from the catalog, voice/catalog.json: what Daimo can install, the models of each part
//! and the modes, each file with its size and SHA-256.

use std::path::{Path, PathBuf};

use serde::Deserialize;

/// The code that runs a model: compiled into Daimo, one per kind of model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    /// NVIDIA Parakeet TDT on the processor (asr::parakeet)
    Parakeet,
    /// whisper.cpp, on the card where there is one (asr::whisper)
    Whisper,
    /// Microsoft's online voices (voice::edge)
    Edge,
    /// Silero v5 in this process, one model with several speakers (voice::local)
    Silero,
    /// a server of the Wyoming protocol at `address`, for either part (wyoming crate): a model of the person's own
    Wyoming,
    /// Holo-3.1 (Qwen3.5 with a vision encoder) through the DLLs of llama.cpp: where on a screenshot
    /// the element a phrase names is (click crate)
    Holo,
}

impl Engine {
    /// The parts it serves: (recognition, the voice, where to click).
    fn parts(self) -> (bool, bool, bool) {
        match self {
            Engine::Parakeet | Engine::Whisper => (true, false, false),
            Engine::Edge | Engine::Silero => (false, true, false),
            Engine::Wyoming => (true, true, false),
            Engine::Holo => (false, false, true),
        }
    }

    /// What it does, for a row in the wrong part.
    fn does(self) -> &'static str {
        match self.parts() {
            (true, _, _) => "recognises",
            (_, true, _) => "is a voice",
            _ => "finds where to click",
        }
    }
}

/// The catalog in the voice folder.
pub const CATALOG: &str = "catalog.json";

/// A mode of the catalog: its id and the folder of its files under voice/ (`modes/<id>`), as a model's `files`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogMode {
    pub id: String,
    pub files: String,
}

/// voice/catalog.json: every model and mode Daimo can install, and their files.
#[derive(Debug, Clone, PartialEq)]
pub struct Catalog {
    pub manifest: models::Manifest,
    pub models: Models,
    pub modes: Vec<CatalogMode>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCatalog {
    base_url: String,
    ear: serde_json::Value,
    mouth: serde_json::Value,
    eye: serde_json::Value,
    modes: Vec<CatalogMode>,
    files: Vec<models::Entry>,
}

impl Catalog {
    /// The catalog of the voice folder `voice`, every row checked as config rows were.
    pub fn read(voice: &Path) -> Result<Self, String> {
        let path = voice.join(CATALOG);
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let raw: RawCatalog = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        let models = serde_json::from_value(serde_json::json!({"ear": raw.ear, "mouth": raw.mouth, "eye": raw.eye})).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self { manifest: models::Manifest { base_url: raw.base_url, files: raw.files }, models, modes: raw.modes })
    }
}

/// One model of the catalog `ear` or `mouth`: `files` the folder of its files in the manifest (under voice/), `cache` the
/// folder of what was compiled for this card (under the state folder), both empty for an online one; `voices` the
/// speakers of a voice model, each a choice of «Рот».
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalModel {
    pub id: String,
    pub label: String,
    pub engine: Engine,
    #[serde(default)]
    pub files: String,
    #[serde(default)]
    pub cache: String,
    #[serde(default)]
    pub voices: Vec<String>,
    /// host:port of a Wyoming server, and how long it may take to answer
    #[serde(default)]
    pub address: String,
    #[serde(default)]
    pub timeout_s: f64,
}

impl LocalModel {
    /// The server of a Wyoming row.
    pub fn server(&self) -> Option<wyoming::Server> {
        (self.engine == Engine::Wyoming).then(|| wyoming::Server {
            address: self.address.clone(),
            timeout: std::time::Duration::from_secs_f64(self.timeout_s),
        })
    }
}

/// The rows of each part, checked as they are read.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(try_from = "RawModels")]
pub struct Models {
    pub ear: Vec<LocalModel>,
    pub mouth: Vec<LocalModel>,
    pub eye: Vec<LocalModel>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawModels {
    ear: Vec<LocalModel>,
    mouth: Vec<LocalModel>,
    /// a table of the person's own may leave the part out
    #[serde(default)]
    eye: Vec<LocalModel>,
}

impl Models {
    /// These rows with the person's own over them: an own row takes the place of the row of its id, a new one is added.
    pub fn with_own(mut self, own: Models) -> Self {
        for (rows, own) in [(&mut self.ear, own.ear), (&mut self.mouth, own.mouth), (&mut self.eye, own.eye)] {
            for row in own {
                match rows.iter_mut().find(|r| r.id == row.id) {
                    Some(r) => *r = row,
                    None => rows.push(row),
                }
            }
        }
        self
    }
}

impl TryFrom<RawModels> for Models {
    type Error = String;

    fn try_from(raw: RawModels) -> Result<Self, String> {
        let mut seen = std::collections::BTreeSet::new();
        let rows = raw.ear.iter().map(|m| ("ear", m)).chain(raw.mouth.iter().map(|m| ("mouth", m))).chain(raw.eye.iter().map(|m| ("eye", m)));
        for (part, m) in rows {
            let id = &m.id;
            let (ear, mouth, eye) = m.engine.parts();
            let serves = match part {
                "ear" => ear,
                "mouth" => mouth,
                _ => eye,
            };
            if !serves {
                return Err(format!("models.{part}: `{id}` {}", m.engine.does()));
            }
            if !seen.insert(id.as_str()) {
                return Err(format!("models: `{id}` twice"));
            }
            let local = !matches!(m.engine, Engine::Edge | Engine::Wyoming);
            if local && m.files.is_empty() {
                return Err(format!("models: `{id}` has no files"));
            }
            if m.engine == Engine::Wyoming {
                if m.address.is_empty() {
                    return Err(format!("models: `{id}` has no address"));
                }
                if m.timeout_s <= 0.0 {
                    return Err(format!("models: `{id}` has no timeout_s"));
                }
                if !m.files.is_empty() {
                    return Err(format!("models: `{id}` is a server: no files"));
                }
            }
            if m.engine == Engine::Silero && m.voices.is_empty() {
                return Err(format!("models: `{id}` has no voices"));
            }
        }
        Ok(Models { ear: raw.ear, mouth: raw.mouth, eye: raw.eye })
    }
}

/// A choice of «Рот»: a speaker of a voice model, or an online model by its id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Voice {
    pub id: String,
    pub online: bool,
    /// the address of the server that reads it, for a voice of a Wyoming row
    pub address: Option<String>,
}

impl Models {
    /// The voices of «Рот» in the order of the table.
    pub fn voices(&self) -> Vec<Voice> {
        self.mouth.iter().flat_map(|m| {
            let online = m.files.is_empty(); // over the network: Microsoft's, or a server's with its address
            let address = (m.engine == Engine::Wyoming).then(|| m.address.clone());
            let ids = if m.voices.is_empty() { vec![m.id.clone()] } else { m.voices.clone() };
            ids.into_iter().map(move |id| Voice { id, online, address: address.clone() })
        }).collect()
    }

    /// The voice `id` when a Wyoming server reads it: a name of its `voices`, or the row's own id for its first voice.
    pub fn server_voice(&self, id: &str) -> Option<voice::local::ServerVoice> {
        self.mouth.iter().filter(|m| m.engine == Engine::Wyoming).find_map(|m| {
            let name = if m.voices.is_empty() { (m.id == id).then_some(None) } else { m.voices.iter().any(|v| v == id).then(|| Some(id.to_string())) }?;
            Some(voice::local::ServerVoice { id: id.into(), server: m.server()?, name })
        })
    }

    /// The model of «Глаз» with this id.
    pub fn eye_model(&self, id: &str) -> Option<&LocalModel> {
        self.eye.iter().find(|m| m.id == id)
    }

    /// The model of recognition with this id.
    pub fn ear_model(&self, id: &str) -> Option<&LocalModel> {
        self.ear.iter().find(|m| m.id == id)
    }
}

/// What its row shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelRow {
    pub id: String,
    pub label: String,
    /// the bytes of its files on disk and of its compiled cache
    pub files_bytes: u64,
    pub cache_bytes: u64,
    /// every file of the manifest is there at its size
    pub installed: bool,
    /// it is the chosen model of its group, and the models are in memory now
    pub active: bool,
    pub loaded: bool,
    /// it is being fetched now
    pub installing: bool,
    /// a server of the person's own: its host:port; nothing of it is on this disk
    pub address: Option<String>,
}

/// Where a model lives on this computer.
pub struct Place<'a> {
    pub voice: &'a Path,
    pub state: &'a Path,
    pub manifest: &'a models::Manifest,
}

impl LocalModel {
    /// The files of the manifest that are this model's.
    fn entries<'a>(&self, manifest: &'a models::Manifest) -> Vec<&'a models::Entry> {
        let prefix = self.files.trim_end_matches('/').to_string() + "/";
        manifest.files.iter().filter(|entry| entry.path.starts_with(&prefix)).collect()
    }

    /// The folder of its compiled cache; None for a model without one: an empty name joined to the state folder would
    /// be the state folder itself.
    fn cache_dir(&self, state: &Path) -> Option<PathBuf> {
        (!self.cache.is_empty()).then(|| state.join(&self.cache))
    }

    /// Every file of the manifest is there at its size.
    pub fn installed(&self, place: &Place) -> bool {
        let there = |entry: &&models::Entry| std::fs::metadata(place.voice.join(&entry.path)).is_ok_and(|meta| meta.len() == entry.size);
        let entries = self.entries(place.manifest);
        !entries.is_empty() && entries.iter().all(there)
    }

    /// Its row, measured now: the files of the manifest that are on disk by their real size, and the whole cache.
    pub fn row(&self, place: &Place, active: bool, loaded: bool, installing: bool) -> ModelRow {
        if self.engine == Engine::Wyoming {
            return ModelRow { id: self.id.clone(), label: self.label.clone(), installed: true, active, loaded: active && loaded,
                address: Some(self.address.clone()), ..Default::default() };
        }
        let files = self.entries(place.manifest).into_iter().map(|entry| place.voice.join(&entry.path));
        ModelRow {
            id: self.id.clone(),
            label: self.label.clone(),
            files_bytes: files.filter_map(|file| std::fs::metadata(file).ok()).map(|meta| meta.len()).sum(),
            cache_bytes: self.cache_dir(place.state).map_or(0, |dir| folder_bytes(&dir)),
            installed: self.installed(place),
            active,
            loaded: active && loaded,
            installing,
            address: None,
        }
    }

    /// Deletes its files and its compiled cache, and nothing else; refused while it is loaded. The bytes freed.
    pub fn delete(&self, place: &Place, loaded: bool) -> Result<u64, String> {
        if loaded {
            return Err(format!("{} is loaded: unload the models first", self.label));
        }
        let mut freed = 0;
        for entry in self.entries(place.manifest) {
            let file = place.voice.join(&entry.path);
            if let Ok(meta) = std::fs::metadata(&file) {
                std::fs::remove_file(&file).map_err(|error| format!("{}: {error}", file.display()))?;
                freed += meta.len();
            }
        }
        if let Some(cache) = self.cache_dir(place.state).filter(|dir| dir.is_dir()) {
            let bytes = folder_bytes(&cache);
            std::fs::remove_dir_all(&cache).map_err(|error| format!("{}: {error}", cache.display()))?;
            freed += bytes;
        }
        Ok(freed)
    }

    /// Fetches its missing files through `get`, each checked by size and SHA-256 (models::fetch). How many came.
    pub fn install(&self, place: &Place, get: &dyn Fn(&str) -> Result<Box<dyn std::io::Read>, String>) -> Result<usize, String> {
        let own = models::Manifest {
            base_url: place.manifest.base_url.clone(),
            files: self.entries(place.manifest).into_iter().cloned().collect(),
        };
        models::fetch(&own, place.voice, get, &|_| {})
    }
}

/// A group of local models («Ухо») with the places they live in, the manifest read once at the start.
pub struct Group {
    pub list: Vec<LocalModel>,
    pub voice: PathBuf,
    pub state: PathBuf,
    pub manifest: models::Manifest,
}

impl Group {
    /// The files of the catalog beside the voice folder (voice/catalog.json); without it a group has nothing to show.
    pub fn load(list: Vec<LocalModel>, voice: &Path, state: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(voice.join(CATALOG)).ok()?;
        let manifest = serde_json::from_str(&text).ok()?;
        Some(Self { list, voice: voice.into(), state: state.into(), manifest })
    }

    pub fn place(&self) -> Place<'_> {
        Place { voice: &self.voice, state: &self.state, manifest: &self.manifest }
    }

    pub fn find(&self, id: &str) -> Option<&LocalModel> {
        self.list.iter().find(|model| model.id == id)
    }

    /// The row of the model `id` now, when the group has it.
    pub fn row(&self, id: &str, active: bool, loaded: bool, installing: Option<&str>) -> Option<ModelRow> {
        self.find(id).map(|model| model.row(&self.place(), active, loaded, installing == Some(id)))
    }
}

/// The model of recognition chosen now (config.json stt, the menu, `[[set]]`): read by the recogniser at each load.
#[derive(Debug)]
pub struct Chosen(std::sync::Mutex<LocalModel>);

impl Chosen {
    /// The model `id` of the table; an id the table does not have is refused with the ones it has.
    pub fn of(models: &Models, id: &str) -> Result<Self, String> {
        let model = models.ear_model(id).ok_or_else(|| {
            let ids: Vec<&str> = models.ear.iter().map(|m| m.id.as_str()).collect();
            format!("stt `{id}` is no model of config.json models.ear: one of {}", ids.join(", "))
        })?;
        Ok(Chosen(std::sync::Mutex::new(model.clone())))
    }

    pub fn get(&self) -> LocalModel {
        self.0.lock().unwrap().clone()
    }

    pub fn set(&self, model: LocalModel) {
        *self.0.lock().unwrap() = model;
    }

    /// Whisper recognises, not Parakeet.
    pub fn whisper(&self) -> bool {
        self.0.lock().unwrap().engine == Engine::Whisper
    }
}

/// The table of the standard config, for the tests of the views built from it.
#[cfg(test)]
pub fn standard() -> Models {
    Catalog::read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice")).unwrap().models
}

/// All the bytes under a folder, or of a file (none when it is not there).
pub(crate) fn folder_bytes(dir: &Path) -> u64 {
    if dir.is_file() {
        return std::fs::metadata(dir).map_or(0, |meta| meta.len());
    }
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| match entry.file_type() {
        Ok(kind) if kind.is_dir() => folder_bytes(&entry.path()),
        Ok(_) => entry.metadata().map_or(0, |meta| meta.len()),
        Err(_) => 0,
    }).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bytes_of_a_model_are_the_size_of_its_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("a.bin"), [0u8; 100]).unwrap();
        std::fs::write(dir.path().join("sub/b.bin"), [0u8; 23]).unwrap();
        assert_eq!(folder_bytes(dir.path()), 123);
        assert_eq!(folder_bytes(&dir.path().join("a.bin")), 100);
        assert_eq!(folder_bytes(&dir.path().join("none")), 0);
    }

    fn entry(root: &Path, path: &str, body: &[u8]) -> models::Entry {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, body).unwrap();
        models::Entry { path: path.into(), size: body.len() as u64, sha256: models::sha256_of(&file).unwrap(), url: None }
    }

    fn whisper() -> LocalModel {
        LocalModel { id: "whisper".into(), label: "Whisper".into(), engine: Engine::Whisper, files: "models/whisper-cpp".into(), cache: "cuda-cache/whisper".into(), voices: Vec::new(), address: String::new(), timeout_s: 0.0 }
    }

    fn models(v: serde_json::Value) -> Result<Models, String> {
        serde_json::from_value(v).map_err(|e| e.to_string())
    }

    /// The models are one table of the config: the code holds no list of engines' ids or of speakers.
    #[test]
    fn the_standard_config_names_the_models_of_each_part() {
        let m = standard();
        assert_eq!(m.ear.iter().map(|m| m.engine).collect::<Vec<_>>(), [Engine::Parakeet, Engine::Whisper]);
        let voices: Vec<(String, bool)> = m.voices().into_iter().map(|v| (v.id, v.online)).collect();
        let want: Vec<(String, bool)> = [("microsoft", true), ("kseniya", false), ("baya", false), ("xenia", false), ("aidar", false), ("eugene", false)]
            .into_iter().map(|(id, online)| (id.to_string(), online)).collect();
        assert_eq!(voices, want);
        assert_eq!(m.ear_model("whisper").map(|m| m.engine), Some(Engine::Whisper));
    }

    /// A Wyoming server is a row of either part with its address and its time to answer, and no files.
    #[test]
    fn a_wyoming_server_is_a_row_of_either_part() {
        let row = serde_json::json!({"id": "w", "label": "W", "engine": "wyoming", "address": "127.0.0.1:10300", "timeout_s": 5});
        let m = models(serde_json::json!({"ear": [row.clone()], "mouth": [{"id": "piper", "label": "Piper", "engine": "wyoming", "address": "127.0.0.1:10200", "timeout_s": 5}]})).unwrap();
        assert_eq!(m.ear[0].server(), Some(wyoming::Server { address: "127.0.0.1:10300".into(), timeout: std::time::Duration::from_secs(5) }));
        assert_eq!(m.voices().iter().map(|v| (v.id.as_str(), v.online)).collect::<Vec<_>>(), [("piper", true)], "a server is not on this computer's disk");
        assert_eq!(standard().ear[0].server(), None);
        let why = |row: serde_json::Value| models(serde_json::json!({"ear": [row], "mouth": []})).unwrap_err();
        assert!(why(serde_json::json!({"id": "w", "label": "W", "engine": "wyoming", "timeout_s": 5})).contains("`w` has no address"));
        assert!(why(serde_json::json!({"id": "w", "label": "W", "engine": "wyoming", "address": "h:1"})).contains("`w` has no timeout_s"));
        assert!(why(serde_json::json!({"id": "w", "label": "W", "engine": "wyoming", "address": "h:1", "timeout_s": 5, "files": "models/x"})).contains("`w` is a server: no files"));
    }

    /// A voice of a server is found by its id: a named voice goes by its name, the row's own id by the server's first.
    #[test]
    fn a_voice_of_a_server_is_found_by_its_id() {
        let mut m = standard();
        m.mouth.push(serde_json::from_value(serde_json::json!({"id": "piper", "label": "Piper", "engine": "wyoming", "address": "h:10200", "timeout_s": 5, "voices": ["ru_RU-irina", "ru_RU-denis"]})).unwrap());
        m.mouth.push(serde_json::from_value(serde_json::json!({"id": "mine", "label": "Mine", "engine": "wyoming", "address": "h:10201", "timeout_s": 5})).unwrap());
        let irina = m.server_voice("ru_RU-irina").unwrap();
        assert_eq!((irina.id.as_str(), irina.server.address.as_str(), irina.name.as_deref()), ("ru_RU-irina", "h:10200", Some("ru_RU-irina")));
        let mine = m.server_voice("mine").unwrap();
        assert_eq!((mine.server.address.as_str(), mine.name), ("h:10201", None));
        assert_eq!(m.server_voice("baya"), None, "Silero's voice is no server's");
        assert_eq!(m.server_voice("piper"), None, "a row with voices is chosen by them");
    }

    /// The catalog (voice/catalog.json) names every model with its files, and the standard config no longer does.
    #[test]
    fn the_catalog_holds_the_models_with_their_files() {
        let voice = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice");
        let catalog = Catalog::read(&voice).unwrap();
        assert!(catalog.models.ear.len() >= 2 && catalog.models.mouth.len() >= 2);
        for m in catalog.models.ear.iter().chain(&catalog.models.mouth).filter(|m| !m.files.is_empty()) {
            assert!(!m.entries(&catalog.manifest).is_empty(), "{}: its files are in the catalog", m.id);
        }
        for mode in &catalog.modes {
            assert!(catalog.manifest.files.iter().any(|e| e.path.starts_with(&format!("{}/", mode.files))), "{}", mode.id);
        }
        let config: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(voice.join("config.json")).unwrap()).unwrap();
        assert!(config.get("models").is_none(), "one place for the models: the catalog");
        assert_eq!(crate::config::Config::load(&voice.join("config.json")).unwrap().models, catalog.models, "the config reads them from it");
    }

    /// The chosen model is a row of the table: its engine decides, never its id.
    #[test]
    fn the_chosen_model_of_recognition_is_a_row_of_the_table() {
        let mut m = standard();
        m.ear[1].id = "whisper-large".into();
        let chosen = Chosen::of(&m, "whisper-large").unwrap();
        assert!(chosen.whisper(), "the engine says Whisper, whatever the id");
        chosen.set(m.ear[0].clone());
        assert!(!chosen.whisper());
        assert_eq!(chosen.get().id, "parakeet");
        let why = Chosen::of(&m, "vosk").unwrap_err();
        assert!(why.contains("vosk") && why.contains("parakeet, whisper-large"), "{why}");
    }

    /// A row is refused as it is read, with what is wrong: never a silent default at the first phrase.
    #[test]
    fn a_wrong_row_is_refused_with_its_reason() {
        let ear = serde_json::json!({"id": "p", "label": "P", "engine": "parakeet", "files": "models/p", "cache": "c"});
        let silero = serde_json::json!({"id": "s", "label": "S", "engine": "silero", "files": "models/s", "voices": ["baya"]});
        let online = serde_json::json!({"id": "microsoft", "label": "M", "engine": "edge"});
        assert!(models(serde_json::json!({"ear": [ear], "mouth": [silero, online]})).is_ok());
        let why = |v: serde_json::Value| models(v).unwrap_err();
        assert!(why(serde_json::json!({"ear": [{"id": "v", "label": "V", "engine": "vosk", "files": "x", "cache": "c"}], "mouth": []})).contains("vosk"));
        assert!(why(serde_json::json!({"ear": [silero], "mouth": []})).contains("`s` is a voice"), "a voice is no model of recognition");
        assert!(why(serde_json::json!({"ear": [], "mouth": [ear]})).contains("`p` recognises"), "nor the other way round");
        assert!(why(serde_json::json!({"ear": [{"id": "p", "label": "P", "engine": "parakeet"}], "mouth": []})).contains("`p` has no files"));
        assert!(why(serde_json::json!({"ear": [], "mouth": [{"id": "s", "label": "S", "engine": "silero", "files": "models/s"}]})).contains("`s` has no voices"));
        assert!(why(serde_json::json!({"ear": [ear, ear], "mouth": []})).contains("`p` twice"));
        assert!(why(serde_json::json!({"ear": [], "mouth": [], "nose": []})).contains("nose"));
    }

    /// «Глаз» (`eye`): the models that find where to click on a screenshot, a part of their own.
    #[test]
    fn a_model_of_the_eye_serves_no_other_part() {
        let ear = serde_json::json!({"id": "p", "label": "P", "engine": "parakeet", "files": "models/p", "cache": "c"});
        let holo = serde_json::json!({"id": "h", "label": "H", "engine": "holo", "files": "models/h"});
        let m = models(serde_json::json!({"ear": [], "mouth": [], "eye": [holo.clone()]})).unwrap();
        assert_eq!(m.eye_model("h").map(|m| m.engine), Some(Engine::Holo));
        assert!(models(serde_json::json!({"ear": [holo.clone()], "mouth": []})).unwrap_err().contains("`h` finds where to click"));
        let why = |v: serde_json::Value| models(v).unwrap_err();
        assert!(why(serde_json::json!({"ear": [], "mouth": [holo]})).contains("`h` finds where to click"));
        assert!(why(serde_json::json!({"ear": [], "mouth": [], "eye": [ear]})).contains("`p` recognises"));
        assert!(why(serde_json::json!({"ear": [], "mouth": [], "eye": [{"id": "g", "label": "G", "engine": "holo"}]})).contains("`g` has no files"));
        assert!(models(serde_json::json!({"ear": [], "mouth": []})).unwrap().eye.is_empty(), "a table without the part has none");
    }

    /// The catalog's eye: Holo-3.1-0.8B through llama.cpp alone (GoClick was removed on 2026-12-12: it missed
    /// 9 clicks of 10 on real pages), every file with its size and hash.
    #[test]
    fn the_catalog_holds_the_models_of_the_eye() {
        let voice = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice");
        let catalog = Catalog::read(&voice).unwrap();
        let ids: Vec<&str> = catalog.models.eye.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["holo-3.1-0.8b"]);
        for m in &catalog.models.eye {
            let files: Vec<&str> = m.entries(&catalog.manifest).iter().map(|e| e.path.rsplit('/').next().unwrap()).collect();
            for f in ["holo-3.1-0.8b-q8_0.gguf", "holo-3.1-0.8b-mmproj-f16.gguf", "holo.json", "llama.dll", "mtmd.dll", "ggml-cuda.dll"] {
                assert!(files.contains(&f), "{}: {f}", m.id);
            }
        }
    }

    /// A voice folder with Whisper (two files), another model and a file of the person beside Whisper's, and a cache.
    fn computer() -> (tempfile::TempDir, tempfile::TempDir, models::Manifest) {
        let (voice, state) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let files = vec![
            entry(voice.path(), "models/whisper-cpp/ggml.bin", &[1; 3000]),
            entry(voice.path(), "models/whisper-cpp/bin/server.exe", &[2; 500]),
            entry(voice.path(), "models/silero-v5-ru/voice.onnx", &[3; 700]),
        ];
        std::fs::write(voice.path().join("models/whisper-cpp/notes.txt"), "mine").unwrap();
        let cache = state.path().join("cuda-cache/whisper/kernels");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(cache.join("a.bin"), [0u8; 1200]).unwrap();
        std::fs::write(cache.join("b.bin"), [0u8; 300]).unwrap();
        (voice, state, models::Manifest { base_url: "https://example.invalid/".into(), files })
    }

    #[test]
    fn a_row_measures_the_files_and_the_compiled_cache_apart() {
        let (voice, state, manifest) = computer();
        let place = Place { voice: voice.path(), state: state.path(), manifest: &manifest };
        let row = whisper().row(&place, true, false, false);
        assert_eq!((row.files_bytes, row.cache_bytes, row.installed), (3500, 1500, true), "the real files, not a number in the code");
        std::fs::write(voice.path().join("models/whisper-cpp/ggml.bin"), [1u8; 10]).unwrap();
        let broken = whisper().row(&place, true, false, false);
        assert_eq!((broken.files_bytes, broken.installed), (510, false), "a file of a wrong size is not installed");
    }

    #[test]
    fn a_loaded_model_is_never_deleted() {
        let (voice, state, manifest) = computer();
        let place = Place { voice: voice.path(), state: state.path(), manifest: &manifest };
        assert!(whisper().delete(&place, true).is_err());
        assert!(voice.path().join("models/whisper-cpp/ggml.bin").is_file(), "nothing went");
    }

    /// A voice or an eye has no compiled cache: its row counts none, and deleting it leaves the state folder alone (an
    /// empty `cache` joined to the state folder is that folder itself, 2026-12-12).
    #[test]
    fn a_model_without_a_cache_never_touches_the_state_folder() {
        let (voice, state, manifest) = computer();
        let model = LocalModel { cache: String::new(), ..whisper() };
        let place = Place { voice: voice.path(), state: state.path(), manifest: &manifest };
        let kept = folder_bytes(state.path());
        assert!(kept > 0);
        assert_eq!(model.row(&place, false, false, false).cache_bytes, 0);
        model.delete(&place, false).unwrap();
        assert_eq!(folder_bytes(state.path()), kept, "the state folder is whole");
    }

    #[test]
    fn deleting_takes_only_the_files_of_the_model_and_its_cache() {
        let (voice, state, manifest) = computer();
        let place = Place { voice: voice.path(), state: state.path(), manifest: &manifest };
        assert_eq!(whisper().delete(&place, false), Ok(5000));
        let row = whisper().row(&place, true, false, false);
        assert_eq!((row.files_bytes, row.cache_bytes, row.installed), (0, 0, false));
        assert!(voice.path().join("models/silero-v5-ru/voice.onnx").is_file(), "another model stays");
        assert!(voice.path().join("models/whisper-cpp/notes.txt").is_file(), "a file the manifest does not name stays");
    }

    #[test]
    fn a_deleted_model_comes_back_through_the_manifest_with_its_checksums() {
        let (voice, state, manifest) = computer();
        let place = Place { voice: voice.path(), state: state.path(), manifest: &manifest };
        let bodies: std::collections::HashMap<String, Vec<u8>> = manifest.files.iter()
            .map(|e| (format!("{}{}", manifest.base_url, e.path), std::fs::read(voice.path().join(&e.path)).unwrap())).collect();
        whisper().delete(&place, false).unwrap();
        let asked = std::sync::Mutex::new(Vec::new());
        let forged = |url: &str| -> Result<Box<dyn std::io::Read>, String> {
            asked.lock().unwrap().push(url.to_string());
            Ok(Box::new(std::io::Cursor::new(vec![9u8; 3000])))
        };
        assert!(whisper().install(&place, &forged).is_err(), "a file that does not match its SHA-256 is refused");
        assert!(!whisper().row(&place, true, false, false).installed);
        let honest = |url: &str| -> Result<Box<dyn std::io::Read>, String> {
            asked.lock().unwrap().push(url.to_string());
            Ok(Box::new(std::io::Cursor::new(bodies[url].clone())))
        };
        assert_eq!(whisper().install(&place, &honest), Ok(2));
        assert!(whisper().row(&place, true, false, false).installed);
        assert!(asked.lock().unwrap().iter().all(|url| url.contains("whisper-cpp")), "only its own files are fetched");
    }
}
