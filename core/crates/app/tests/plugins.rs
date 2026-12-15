//! The plugins of Daimo (the browser extension, the Obsidian plugin, the Cursor extension) keep their own tests in
//! JavaScript. They run with the core's tests, so a later fix in the core or in a plugin cannot quietly bring back a
//! bug a plugin test was written for (2026-12-03: the browser's page that loaded before the command was read).
use std::path::Path;

fn node_tests(dir: &str) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").join(dir);
    let out = spawn::command("node").arg("--test").current_dir(&root).output()
        .unwrap_or_else(|e| panic!("node is needed to run the tests of {dir}: {e}"));
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "the tests of {dir} fail:\n{}", text.lines().filter(|l| l.starts_with("not ok") || l.starts_with("# ")).collect::<Vec<_>>().join("\n"));
}

#[test]
fn the_tests_of_the_browser_extension_pass() {
    node_tests("browser-extension");
}

#[test]
fn the_tests_of_the_obsidian_plugin_pass() {
    node_tests("obsidian-plugin");
}

#[test]
fn the_tests_of_the_cursor_extension_pass() {
    node_tests("cursor-extension");
}

/// The version each plugin names, beside a fingerprint of its code (tests/plugin-versions.json). Daimo copies a
/// plugin's code by its content, but the running plugin reloads only for a version other than its own, and the journal
/// proves an update by the version each window reports (plugin_update.rs). Code changed under the same version would
/// be copied and never loaded: this test fails then and names what to write.
#[test]
fn a_plugin_whose_code_changed_names_a_new_version() {
    use sha2::Digest as _;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let record_file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/plugin-versions.json");
    let record: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&record_file).unwrap_or_else(|_| "{}".into())).unwrap();
    let mut wrong = Vec::new();
    for (dir, manifest) in [("browser-extension", "manifest.json"), ("obsidian-plugin", "manifest.json"), ("cursor-extension", "package.json")] {
        let folder = root.join(dir);
        let mut names: Vec<String> = std::fs::read_dir(&folder).unwrap().flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| (n.ends_with(".js") && !n.ends_with(".test.js")) || matches!(n.as_str(), "manifest.json" | "package.json" | "styles.css"))
            .collect();
        names.sort();
        let mut hash = sha2::Sha256::new();
        for n in &names {
            // the line ends git gives on another machine do not change the code
            let text = std::fs::read_to_string(folder.join(n)).unwrap().replace("\r\n", "\n");
            hash.update(n.as_bytes());
            hash.update([0]);
            hash.update(text.as_bytes());
            hash.update([0]);
        }
        let code: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        let version = serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(folder.join(manifest)).unwrap()).unwrap()["version"].as_str().unwrap().to_string();
        let (was_version, was_code) = (record[dir]["version"].as_str().unwrap_or(""), record[dir]["code"].as_str().unwrap_or(""));
        if code != was_code && version == was_version {
            wrong.push(format!("{dir}: the code changed, raise \"version\" in its {manifest}"));
        } else if code != was_code || version != was_version {
            wrong.push(format!("{dir}: write into tests/plugin-versions.json \"{dir}\": {{\"version\": \"{version}\", \"code\": \"{code}\"}}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A tester asked to «установить плагин» and the model went to the Chrome Web Store, «Продукт недоступен»
/// (t-858dd2be, 2026-12-02). Every prompt a tester talks to says the plugins are in no store and how to install one.
#[test]
fn every_prompt_says_the_plugins_are_in_no_store_and_how_to_install_them() {
    let prompts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice/prompts");
    for name in ["assistant.txt", "tutor.txt", "welcome.txt"] {
        let text = std::fs::read_to_string(prompts.join(name)).unwrap();
        assert!(text.contains("in no store"), "{name} says the plugins are in no store");
        assert!(text.contains("[[set: plugin = browser]]"), "{name} names how to install the browser's");
    }
}

/// The author (2026-12-03): the time of a card is the model's, never Daimo's constant. The prompts say how to give it,
/// as a hint has it: [[set 4s: …]] for a setting, [[remember 4s: …]] for a memory, and that no time shows no card.
#[test]
fn the_prompts_say_the_model_writes_the_time_of_a_card() {
    let prompts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice/prompts");
    for name in ["assistant.txt", "tutor.txt"] {
        let text = std::fs::read_to_string(prompts.join(name)).unwrap();
        assert!(text.contains("[[set 4s: KEY = VALUE]]") && text.contains("no card"), "{name} says how a setting's card gets its time");
    }
    let memory = std::fs::read_to_string(prompts.join("memory.txt")).unwrap();
    assert!(memory.contains("[[remember 4s:") && memory.contains("no card"), "memory.txt says how a memory's card gets its time");
}
