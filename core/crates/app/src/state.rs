//! Where the program keeps its own data (talks, voice print, compiled networks, what the browser reports), shared by
//! daimo-core and daimo-browser-host so that both look in one place.

use std::path::{Path, PathBuf};

/// %LOCALAPPDATA%\Daimo, where Windows keeps a program's own data, unless an older install keeps it in
/// %LOCALAPPDATA%\Tutor (up to 0.1.45) or in ~/.tutor-mcp (the first ones).
pub fn state_dir() -> PathBuf {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default();
    state_in(&home, std::env::var_os("LOCALAPPDATA").map(PathBuf::from).as_deref())
}

pub fn state_in(home: &Path, local: Option<&Path>) -> PathBuf {
    let old = home.join(".tutor-mcp");
    match local {
        Some(local) if !old.is_dir() => spawn::names::folder_in(local),
        _ => old,
    }
}
