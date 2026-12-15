use std::fs;
use std::path::Path;

#[test]
fn navigation_is_explicit_in_both_modes_and_their_periodic_reminders() {
    let prompts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice/prompts");
    for mode in ["tutor", "assistant"] {
        for suffix in ["", "-reminder"] {
            let name = format!("{mode}{suffix}.txt");
            let text = fs::read_to_string(prompts.join(&name)).unwrap().replace("\r\n", "\n");
            if suffix.is_empty() {
                assert!(text.starts_with("STRICT COMMAND RULES"), "{name}: commands must come first");
                assert!(text.contains("Commands\n"), "{name}: expose a command tree");
                assert!(text.contains("[Command error"), "{name}: explain error feedback");
            }
            // the assistant goes to users: its examples name the user's folder, not the author's (prompt::fill)
            let (vault, project) = ("{workspace} | Notes", "C:/Code/project");
            for marker in [
                "[[goto: browser | https://example.com/path]]".to_string(),
                format!("[[goto: obsidian | {vault}/Name.md:LINE]]"),
                format!("[[goto: obsidian | {vault}/Name.canvas:#cardid:LINE]]"),
                format!("[[goto: cursor | {project} | src/file.py:LINE]]"),
                format!("[[goto: cursor | {project}]]"),
                "[[goto: obsidian @ left |".to_string(),
                "[[goto: telegram]]".to_string(),
            ] {
                assert!(text.contains(&marker), "{name} does not expose {marker}");
            }
            assert!(!text.contains("[[open:"), "{name} uses the removed open");
            assert!(!text.contains(".canvas#"), "{name} writes a card without the colon of the grammar");
            assert!(!text.contains("[[window:"), "{name} uses window, which goto replaced");
            assert!(!text.contains("768x830") && !text.contains("X,Y WxH"), "{name} teaches pixels: goto places a window by left, right, center or full");
            assert!(!text.contains("[[goto: Inner Firmament |"), "{name} names no application");
            assert!(!text.contains("[[open: Inner Firmament"), "{name} opens a note with open");
            assert!(!text.contains("[[open: wan-dit-lab"), "{name} opens a project with open");
            assert!(!text.contains("[[goto: 521]]"), "{name} recommends a refused shorthand");
            assert!(!text.contains("[[goto: 519,523-524]]"), "{name} recommends a refused shorthand");
        }
    }
}

#[test]
fn every_mode_stays_silent_with_wait_and_never_with_a_lone_ellipsis() {
    // 2026-11-26: a phrase not meant for Daimo, noise or a thought broken off gets [[wait]] in every mode
    let prompts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice/prompts");
    for name in ["assistant.txt", "tutor.txt", "welcome.txt", "../modes/director/prompt.txt"] {
        let text = fs::read_to_string(prompts.join(name)).unwrap();
        assert!(text.contains("[[wait]]"), "{name}: the silence rule with [[wait]]");
    }
    for name in ["assistant.txt", "tutor.txt", "assistant-reminder.txt", "tutor-reminder.txt", "../modes/director/reminder.txt"] {
        let text = fs::read_to_string(prompts.join(name)).unwrap();
        assert!(!text.contains("Say only …") && !text.contains("before the …"), "{name}: still silent with …");
    }
}

#[test]
fn the_release_prompts_hold_no_words_of_one_language() {
    // 2026-11-27: the words of the user's language come from the locales through {prompt.KEY} (app config prompt_words)
    let prompts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice/prompts");
    let cyrillic = |c: char| ('\u{0400}'..='\u{04FF}').contains(&c);
    for name in ["assistant.txt", "assistant-reminder.txt", "tutor.txt", "tutor-reminder.txt", "../modes/director/prompt.txt", "../modes/director/reminder.txt", "welcome.txt"] {
        let text = fs::read_to_string(prompts.join(name)).unwrap();
        let words: Vec<&str> = text.split(|c: char| !cyrillic(c)).filter(|w| !w.is_empty()).collect();
        assert!(words.is_empty(), "{name} has words of one language: {words:?}");
    }
}
