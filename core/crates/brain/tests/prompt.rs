use std::fs;

use brain::prompt::{build, forget, load, save, session_file, Saved};

#[test]
fn codex_conversation_survives_a_prompt_change() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("session.json");
    let saved = Saved { id: "last".into(), prompt: "old".into(), cwd: None, remote: None };
    save(&path, &saved).unwrap();
    assert_eq!(brain::prompt::load_codex(&path), Some(saved));
}

#[test]
fn the_hash_is_the_one_the_python_tutor_computes() {
    let d = tempfile::tempdir().unwrap();
    let (prompts, memory) = (d.path().join("prompts"), d.path().join("memory"));
    fs::create_dir_all(&prompts).unwrap();
    fs::create_dir_all(&memory).unwrap();
    fs::write(prompts.join("tutor.txt"), "Hello.\n\n").unwrap();
    let p = build(&prompts, &memory, "tutor", "\n\nPacks.").unwrap();
    assert_eq!(p.hash, "250c2a6d166c", "hashlib.sha1(('tutor' + 'Hello.').encode()).hexdigest()[:12]");
    assert_eq!(p.text, "Hello.\n\nPacks.\n");
    fs::write(memory.join("rules-tutor.md"), "\n- be short\n").unwrap();
    let p = build(&prompts, &memory, "tutor", "").unwrap();
    assert_eq!(p.hash, "ecc9c4276c79");
    assert!(p.text.ends_with("Rules I have approved:\n- be short\n"));
}

#[test]
fn a_conversation_is_taken_back_after_its_prompt_changed() {
    // Since 78b61fd (2026-11-13) a changed prompt no longer drops the conversation: the new prompt goes to the brain
    // at each start, the history stays (talk.rs switching_provider_while_muted_preserves_both_saved_chats checks the same through the app).
    let d = tempfile::tempdir().unwrap();
    let path = session_file(d.path(), "tutor");
    assert!(path.ends_with("voice-session.json"));
    assert!(session_file(d.path(), "director").ends_with("voice-session-director.json"));
    let saved = Saved { id: "abc".into(), prompt: "250c2a6d166c".into(), cwd: None, remote: Some("cse_1".into()) };
    save(&path, &saved).unwrap();
    assert_eq!(load(&path, "250c2a6d166c"), Some(saved.clone()));
    assert_eq!(load(&path, "000000000000"), Some(saved));
    forget(&path);
    assert_eq!(load(&path, "250c2a6d166c"), None);
}

#[test]
fn the_python_tutors_file_reads() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("voice-session.json");
    fs::write(&path, r#"{"id": "f4124d71", "prompt": "a2f08162940c", "cwd": "C:\\Inner Firmament", "remote": null}"#)
        .unwrap();
    let s = load(&path, "a2f08162940c").unwrap();
    assert_eq!(s.cwd.as_deref(), Some("C:\\Inner Firmament"));
    assert_eq!(s.remote, None);
}
#[test]
fn demo_has_its_own_prompt_and_claude_history() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice");
    let p = brain::prompt::build_from(&demo_text(&root), &root.join("memory"), "demo", "", &Default::default());
    assert!(p.text.contains("first create it empty"), "the demo's own rule of making a document in sight");
    assert!(!p.text.contains("You are my tutor: I derive"));
    assert_ne!(brain::prompt::session_file(&root, "demo"), brain::prompt::session_file(&root, "tutor"));
}

/// The prompt names the folder the user chose, not the author's: {workspace} is filled at start, and what only one
/// user wants (the author's Live, notes and thesis) comes from that user's own file.
#[test]
fn the_prompt_names_the_users_folder_and_adds_the_users_own_lines() {
    let d = tempfile::tempdir().unwrap();
    let (prompts, memory, own) = (d.path().join("prompts"), d.path().join("memory"), d.path().join("user"));
    fs::create_dir_all(&prompts).unwrap();
    fs::create_dir_all(&own).unwrap();
    fs::write(prompts.join("assistant.txt"), "Note: [[goto: obsidian | {workspace} | Notes/Name.md:1]].").unwrap();
    let place = brain::prompt::Place { workspace: "D:/Vault".into(), own: Some(own.clone()), words: Vec::new(), ..Default::default() };
    let p = brain::prompt::build_with(&prompts, &memory, "assistant", "", &place).unwrap();
    assert_eq!(p.text, "Note: [[goto: obsidian | D:/Vault | Notes/Name.md:1]].\n");
    fs::write(own.join("prompt-assistant.md"), "Live is started by start_live.ps1.\n").unwrap();
    let with_own = brain::prompt::build_with(&prompts, &memory, "assistant", "", &place).unwrap();
    assert!(with_own.text.ends_with("Live is started by start_live.ps1.\n"), "{}", with_own.text);
    assert_ne!(with_own.hash, p.hash, "the user's own lines are part of the prompt");
    let none = brain::prompt::Place { workspace: String::new(), own: None, words: Vec::new(), ..Default::default() };
    let p = brain::prompt::build_with(&prompts, &memory, "assistant", "", &none).unwrap();
    assert!(!p.text.contains("{workspace}"), "no folder chosen yet: {}", p.text);
}

/// A prompt holds no words of one language: «запустил» is `{prompt.started}`, filled from the locale of the user.
#[test]
fn the_words_of_the_users_language_fill_their_places() {
    let d = tempfile::tempdir().unwrap();
    let (prompts, memory) = (d.path().join("prompts"), d.path().join("memory"));
    fs::create_dir_all(&prompts).unwrap();
    fs::write(prompts.join("assistant.txt"), "Say «{prompt.started}» in {workspace}.").unwrap();
    let words = vec![("started".to_string(), "запустил".to_string())];
    let place = brain::prompt::Place { workspace: "D:/Vault".into(), own: None, words: words.clone(), ..Default::default() };
    let p = brain::prompt::build_with(&prompts, &memory, "assistant", "", &place).unwrap();
    assert_eq!(p.text, "Say «запустил» in D:/Vault.\n");
    assert_eq!(brain::prompt::fill("«{prompt.started}»", "", &words), "«запустил»", "a reminder is filled the same way");
}

/// The memory of the user goes into the constant part of the prompt, after the rules of the mode, and the rules are
/// cut to their budget (config memory.file_bytes) at the end of a line.
#[test]
fn the_memory_follows_the_rules_and_the_rules_keep_their_budget() {
    let d = tempfile::tempdir().unwrap();
    let (prompts, memory) = (d.path().join("prompts"), d.path().join("memory"));
    fs::create_dir_all(&prompts).unwrap();
    fs::create_dir_all(&memory).unwrap();
    fs::write(prompts.join("assistant.txt"), "Base.").unwrap();
    fs::write(memory.join("rules-assistant.md"), "- one\n- two\n- three\n").unwrap();
    let place = brain::prompt::Place { memory: "Memory: the index.".into(), rules_bytes: 12, ..Default::default() };
    let p = brain::prompt::build_with(&prompts, &memory, "assistant", "\n\nPacks.", &place).unwrap();
    assert_eq!(p.text, "Base.\n\nRules I have approved:\n- one\n- two\n\nMemory: the index.\n\nPacks.\n");
}

/// `{include:FILE}` puts a file of the prompts folder in its place, filled like the prompt itself: the demo is the
/// assistant and its own lines, never a copy of the assistant that drifts from it. A file that is not there (the
/// private demo script is not in a release) leaves nothing.
#[test]
fn a_prompt_includes_another_file_of_the_prompts_folder() {
    let d = tempfile::tempdir().unwrap();
    let (prompts, memory) = (d.path().join("prompts"), d.path().join("memory"));
    fs::create_dir_all(&prompts).unwrap();
    fs::write(prompts.join("assistant.txt"), "Base in {workspace}.\n").unwrap();
    fs::write(prompts.join("script.md"), "# Script\n1. step\n").unwrap();
    fs::write(prompts.join("demo.txt"), "{include:assistant.txt}\n\nDEMO.\n\n{include:script.md}\n\n{include:absent.md}").unwrap();
    let place = brain::prompt::Place { workspace: "D:/Vault".into(), ..Default::default() };
    let p = brain::prompt::build_with(&prompts, &memory, "demo", "", &place).unwrap();
    assert_eq!(p.text, "Base in D:/Vault.\n\nDEMO.\n\n# Script\n1. step\n\n\n");
}

/// The demo prompt of the product: the freshest assistant, whole, then the whole demo script as it is in its file.
#[test]
fn the_demo_prompt_is_the_current_assistant_and_the_whole_script() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice");
    let prompts = root.join("prompts");
    let p = brain::prompt::build_from(&demo_text(&root), &root.join("memory"), "demo", "", &Default::default());
    let assistant = brain::prompt::fill(fs::read_to_string(prompts.join("assistant.txt")).unwrap().trim_end(), "", &[]);
    assert!(p.text.starts_with(&assistant), "the demo begins with the assistant as it is now");
    assert!(p.text.contains("Why divide by this?"), "the active demo is English attention");
    assert!(p.text.contains("Remember, always show the code next to the formula."), "the demo includes a request to remember");
    assert!(p.text.contains("Begin the longer spoken explanation"), "the opening leaves time for a voice interruption");
    assert!(p.text.contains("[[remember 4s: Always show the code next to the formula when explaining.]]"), "one direct preference action");
    assert!(p.text.contains("[set: rate_percent=…] with my next phrase"), "Daimo sends the applied speed change with the next phrase");
    assert!(p.text.contains("[[step: Why divide by sqrt d?]]"), "the explanation advances through a prepared hint step");
    assert!(p.text.contains("How does softmax mix values?"), "the explanation offers a meaningful alternative");
    assert!(p.text.contains("[[edit:"), "the explanation adds visible text");
    assert!(p.text.contains("What should we divide this variance by?"), "the explanation ends with a spoken question");
    assert!(p.text.contains("We should divide this by d."), "the second selection supplies the missing operation");
    assert!(p.text.contains("attention-check.ps1"), "the agent launches the real check");
    assert!(p.text.contains("attention_check.py"), "the agent writes a new Python file during the take");
    assert!(p.text.contains("-ExamplePath"), "the terminal runs the file that was written on screen");
    // the demo of 2026-12-05 (core.log 20:02:13): the check went through the model's own Bash, which asked for an
    // approval, and the take stood still until the person complained
    assert!(!p.text.contains("native background shell"), "the model's own shell waits for an approval");
    assert!(p.text.contains("Launch it only with Daimo's [[run: …]]"), "the check runs through Daimo, which asks nothing");
    // «Reset everything» (core.log 20:07:53): «The speech rate is still 81, because I don't know your starting value»
    assert!(p.text.contains("[[set: rate_percent = 20]]"), "the starting speech rate of a take is named");
    let script = fs::read_to_string(root.join("modes/demo/demo-attention.txt")).unwrap();
    assert!(p.text.contains(script.trim()), "the whole script, as in its file");
    assert!(p.text.find(script.trim()).unwrap() > assistant.len(), "the script follows the assistant");
    assert!(!p.text.contains("Проверь почту"), "the previous scenario stays out of the active demo");
}

/// The demo as the app reads its folder (app modes.rs, `base: "assistant"`): the assistant, then the demo's own prompt.
fn demo_text(voice: &std::path::Path) -> String {
    let prompts = voice.join("prompts");
    let demo = voice.join("modes/demo");
    let assistant = brain::prompt::include(fs::read_to_string(prompts.join("assistant.txt")).unwrap().trim_end(), &prompts);
    let own = brain::prompt::include(fs::read_to_string(demo.join("prompt.txt")).unwrap().trim(), &demo);
    format!("{assistant}\n\n{own}")
}
