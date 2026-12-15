//! Where the program keeps its own data (talks, voice print, compiled networks, what the browser reports), shared by
//! tutor-core and tutor-browser-host so that both look in one place.

use std::path::{Path, PathBuf};

/// %LOCALAPPDATA%\Tutor, where Windows keeps a program's own data, unless an older install keeps it in ~/.tutor-mcp.
pub fn state_dir() -> PathBuf {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default();
    state_in(&home, std::env::var_os("LOCALAPPDATA").map(PathBuf::from).as_deref())
}

pub fn state_in(home: &Path, local: Option<&Path>) -> PathBuf {
    let old = home.join(".tutor-mcp");
    match local {
        Some(local) if !old.is_dir() => local.join("Tutor"),
        _ => old,
    }
}
