//! The formula recognizer is wanted while a PDF is open in Obsidian: the plugin writes "1" or "0" to ~/.tutor-mcp/pdf-open.
//! Daimo's scheduler (preload.rs) loads the recognizer onto the video card on "1" and switches it off (the card freed)
//! on "0".

use std::path::{Path, PathBuf};
use std::time::Duration;

/// The flag file and what it said last.
pub struct Flag {
    path: PathBuf,
    open: bool,
}

impl Flag {
    pub fn new(path: PathBuf) -> Self {
        Self { path, open: false }
    }

    /// Reads the flag once: Some(true) when it turned on, Some(false) when it turned off, None when it stayed.
    pub fn changed(&mut self) -> Option<bool> {
        let open = std::fs::read_to_string(&self.path).is_ok_and(|t| t.trim() == "1");
        (open != self.open).then(|| {
            self.open = open;
            open
        })
    }

    /// Watches the flag on its own thread every `every` and tells `on` each change.
    pub fn watch(mut self, every: Duration, on: impl Fn(bool) + Send + 'static) {
        std::thread::spawn(move || loop {
            if let Some(open) = self.changed() {
                on(open);
            }
            std::thread::sleep(every);
        });
    }
}

pub fn flag_path(state_dir: &Path) -> PathBuf {
    state_dir.join("pdf-open")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flag_tells_each_open_and_close_once() {
        let d = tempfile::tempdir().unwrap();
        let path = flag_path(d.path());
        let mut flag = Flag::new(path.clone());
        assert_eq!(flag.changed(), None, "no file: closed, as at the start");
        std::fs::write(&path, "1").unwrap();
        assert_eq!(flag.changed(), Some(true));
        assert_eq!(flag.changed(), None, "told once");
        std::fs::write(&path, "0").unwrap();
        assert_eq!(flag.changed(), Some(false));
        assert_eq!(flag.changed(), None);
    }
}
