//! The log, in the Python tutor's form: `[HH:MM:SS] tag: text`, one line each, flushed at once.
//!
//! The program is a window of Windows, so a tester sees no console. Where the lines go: to the standard output when
//! someone gives one (the author's autostart redirects it into voice/core.log, a terminal attached to), else to
//! core.log in the tutor's own data folder (%LOCALAPPDATA%\Daimo), which nothing else would ever show.

use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

/// Where the lines of the log go.
#[derive(Debug, PartialEq)]
pub enum Target {
    Stdout,
    File(PathBuf),
}

/// The standard output when there is one, else a file in the data folder.
pub fn target(has_stdout: bool, state_dir: PathBuf) -> Target {
    if has_stdout {
        Target::Stdout
    } else {
        Target::File(state_dir.join("core.log"))
    }
}

/// Whether the process was given a standard output (a console or a redirect).
fn has_stdout() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Console::{GetStdHandle, STD_OUTPUT_HANDLE};
        // SAFETY: a query of the handle Windows gave this process
        let h = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
        !h.is_null() && h as isize != -1
    }
    #[cfg(not(windows))]
    true
}

static FILE: OnceLock<Option<Mutex<std::fs::File>>> = OnceLock::new();

pub fn say_log(tag: &str, text: &str) {
    let line = format!("[{}] {tag}: {text}\n", chrono::Local::now().format("%H:%M:%S"));
    let file = FILE.get_or_init(|| match target(has_stdout(), crate::config::state_dir()) {
        Target::Stdout => None,
        Target::File(path) => {
            let _ = std::fs::create_dir_all(path.parent().unwrap_or(std::path::Path::new(".")));
            std::fs::OpenOptions::new().create(true).append(true).open(path).ok().map(Mutex::new)
        }
    });
    match file {
        Some(f) => {
            let mut f = f.lock().unwrap();
            let _ = f.write_all(line.as_bytes());
        }
        None => {
            let mut out = std::io::stdout().lock();
            let _ = out.write_all(line.as_bytes());
            let _ = out.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_standard_output_the_log_goes_to_the_data_folder() {
        assert_eq!(target(true, PathBuf::from("D:/T")), Target::Stdout, "the author's redirect into voice/core.log");
        assert_eq!(target(false, PathBuf::from("D:/T")), Target::File(PathBuf::from("D:/T/core.log")), "a tester: no console");
    }
}
