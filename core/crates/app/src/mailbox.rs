//! A folder other programs drop messages into (a project thread, the coordinator): each `.txt` file is one message
//! for the model, taken in name order and removed once read, so it is said once.

use std::path::Path;

/// The messages waiting in the folder, oldest name first; the files are removed. A missing folder is no messages.
pub fn take(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<_> =
        entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "txt")).collect();
    files.sort();
    let mut out = Vec::new();
    for f in files {
        let Ok(text) = std::fs::read_to_string(&f) else { continue }; // still being written: next time
        if std::fs::remove_file(&f).is_err() {
            continue; // not removed means it would come again: it waits
        }
        let text = text.trim_start_matches('\u{feff}').trim();
        if !text.is_empty() {
            out.push(text.to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_text_files_in_name_order_once() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("2.txt"), "второе\n").unwrap();
        std::fs::write(d.path().join("1.txt"), "\u{feff}первое").unwrap(); // PowerShell's utf8 starts with a BOM
        std::fs::write(d.path().join("skip.tmp"), "пишется").unwrap();
        std::fs::write(d.path().join("3.txt"), "  \n").unwrap();
        assert_eq!(take(d.path()), ["первое", "второе"]);
        assert!(take(d.path()).is_empty());
        assert!(d.path().join("skip.tmp").exists());
        assert!(!d.path().join("3.txt").exists());
    }

    #[test]
    fn missing_folder_is_no_messages() {
        let d = tempfile::tempdir().unwrap();
        assert!(take(&d.path().join("none")).is_empty());
    }
}
