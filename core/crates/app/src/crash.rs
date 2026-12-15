//! What a panic leaves behind. The log of a run is written anew at the next start, so a panic of the window thread
//! that ended Daimo left nothing (2026-11-29 08:38). The hook appends each panic, its thread, place and backtrace, to
//! `crash.log` in the state folder, a file that is never written over. At the next start the panics not counted yet
//! go to the journal as one event of numbers only, and the journal goes to the author as `share` lets it.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// The line that opens each record of `crash.log`: the records are counted by it.
const HEAD: &str = "=== panic ";

/// The file of the records in the state folder.
pub fn file(state_dir: &Path) -> PathBuf {
    state_dir.join("crash.log")
}

/// One record: when, which version, which thread, where, what it said, and the backtrace.
pub fn record(time: &str, version: &str, thread: &str, place: &str, message: &str, backtrace: &str) -> String {
    format!("{HEAD}{time} v{version} thread {thread}\nat {place}\n{message}\n{backtrace}\n\n")
}

/// The words of a panic: its message when it is a string, else nothing.
fn message(payload: &(dyn std::any::Any + Send)) -> String {
    payload.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| payload.downcast_ref::<String>().cloned()).unwrap_or_default()
}

static WRITTEN: AtomicUsize = AtomicUsize::new(0);

/// The hook: each panic of this run is appended to `crash.log` before the standard hook prints it, at most `most` of
/// them (config crash_log.records_per_run): a panic repeated at every frame does not fill the disk.
pub fn install(state_dir: PathBuf, most: usize) {
    let standard = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if WRITTEN.fetch_add(1, Ordering::SeqCst) < most {
            let thread = std::thread::current();
            let place = info.location().map_or_else(String::new, |l| format!("{}:{}:{}", l.file(), l.line(), l.column()));
            let backtrace = std::backtrace::Backtrace::force_capture().to_string();
            let time = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
            let text = record(&time, env!("CARGO_PKG_VERSION"), thread.name().unwrap_or("unnamed"), &place, &message(info.payload()), &backtrace);
            let _ = std::fs::create_dir_all(&state_dir);
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file(&state_dir)) {
                let _ = f.write_all(text.as_bytes());
            }
        }
        standard(info);
    }));
}

/// The panics of `log` after the first `counted`: how many, and the line and column of the last one.
pub fn unreported(log: &str, counted: usize) -> Option<(usize, u32, u32)> {
    let heads: Vec<usize> = log.match_indices(HEAD).map(|(i, _)| i).collect();
    let new = heads.len().checked_sub(counted).filter(|&n| n > 0)?;
    let last = &log[*heads.last()?..];
    let place = last.lines().nth(1).and_then(|l| l.strip_prefix("at ")).unwrap_or_default();
    let mut numbers = place.rsplit(':').map(|p| p.parse::<u32>().unwrap_or(0));
    let column = numbers.next().unwrap_or(0);
    let line = numbers.next().unwrap_or(0);
    Some((new, line, column))
}

/// At the start: the panics since the last start become one journal event of numbers only (their count, the line and
/// the column of the last one), and the count is kept in `crash-reported.txt`.
pub fn report(state_dir: &Path) {
    let log = std::fs::read_to_string(file(state_dir)).unwrap_or_default();
    let mark = state_dir.join("crash-reported.txt");
    let counted = std::fs::read_to_string(&mark).ok().and_then(|t| t.trim().parse().ok()).unwrap_or(0);
    let Some((new, line, column)) = unreported(&log, counted) else { return };
    crate::journal::jlog("crash", event(new, line, column));
    let _ = std::fs::write(&mark, (counted + new).to_string());
    crate::log::say_log("crash", &format!("{new} panic(s) since the last start, see {}", file(state_dir).display()));
}

/// The event of the journal: numbers only, so that no words of the program or of the person ever go with it.
pub fn event(new: usize, line: u32, column: u32) -> serde_json::Value {
    serde_json::json!({"crashes": new, "line": line, "column": column})
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two runs append, nothing is written over; the next start counts only what it has not counted.
    #[test]
    fn panics_are_appended_and_counted_once() {
        let mut log = record("2026-11-29 08:38:27", "0.1.14", "ui", "crates\\trayui\\src\\popup.rs:1935:24", "index out of bounds", "0: frame");
        assert!(log.contains("thread ui") && log.contains("index out of bounds") && log.contains("0: frame"));
        assert_eq!(unreported(&log, 0), Some((1, 1935, 24)));
        assert_eq!(unreported(&log, 1), None, "counted at the last start");
        log.push_str(&record("2026-11-30 10:00:00", "0.1.15", "main", "src\\a.rs:7:3", "x", ""));
        assert_eq!(unreported(&log, 1), Some((1, 7, 3)), "the new one, its place the last one's");
        assert_eq!(unreported("", 0), None);
    }

    /// The event carries numbers only: the journal with `share` numbers keeps it whole, nothing is cut.
    #[test]
    fn the_crash_event_has_no_words() {
        let e = event(2, 1935, 24);
        assert_eq!(crate::journal::kept(crate::journal::Share::Numbers, e.clone()), Some(e));
    }
}
