//! 2026-12-14: Russian words in the program's code reach an English interface (the mode change said «Перехожу в режим»).
//! What Daimo says or shows is in locale/*.json; the code holds no Cyrillic text outside the places listed here.
use std::path::{Path, PathBuf};

/// Files whose Russian is their purpose: letter rules, the Russian speech model, the bilingual installer, the
/// builders of benchmark cases, the model-facing feedback prompt with the words that end it.
const ALLOWED: [&str; 5] = ["voice/src/translit.rs", "silero/", "setup/src/menu_ui.rs", "bench/", "app/src/feedback.rs"];

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            if !matches!(p.file_name().and_then(|n| n.to_str()), Some("target" | "tests" | "examples" | "locale")) {
                sources(&p, out);
            }
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn the_code_outside_the_locale_files_holds_no_russian_text() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    sources(&crates, &mut files);
    let cyrillic = |c: char| ('\u{400}'..='\u{4ff}').contains(&c);
    let mut found = Vec::new();
    for f in files {
        let name = f.to_string_lossy().replace('\\', "/");
        if ALLOWED.iter().any(|a| name.contains(a)) {
            continue;
        }
        let text = std::fs::read_to_string(&f).unwrap();
        for (n, line) in text.lines().enumerate() {
            if line.trim_start().starts_with("#[cfg(test)]") || line.trim_start().starts_with("#[cfg(all(test") {
                break;
            }
            let code = line.split("//").next().unwrap_or("");
            if code.chars().any(cyrillic) && !code.contains("say_log(") {
                found.push(format!("{name}:{}: {}", n + 1, line.trim()));
            }
        }
    }
    assert!(found.is_empty(), "Russian text in the code, move it to locale/*.json:\n{}", found.join("\n"));
}
