//! Every child process of Daimo, its installer and its tests starts here, without a console window of its own: a
//! console program started from Daimo (which has no console) would otherwise open a window on the desktop.

use std::ffi::OsStr;

pub mod names;

/// CREATE_NO_WINDOW of the process creation flags of Windows: a console program gets no console window. A program
/// with windows of its own (Notepad, Cursor) shows them as before. Source: Microsoft, «Process Creation Flags»,
/// https://learn.microsoft.com/en-us/windows/win32/procthread/process-creation-flags
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// A command for `program` that opens no console window.
pub fn command(program: impl AsRef<OsStr>) -> std::process::Command {
    #[allow(clippy::disallowed_methods)]
    let mut c = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

/// The same for the asynchronous command of tokio (the assistants run under it).
#[cfg(feature = "tokio")]
pub fn tokio_command(program: impl AsRef<OsStr>) -> tokio::process::Command {
    tokio::process::Command::from(command(program))
}

/// The largest JIT cache CUDA allows, bytes. Source: NVIDIA, CUDA C++ Programming Guide 13.2, «CUDA Environment
/// Variables», CUDA_CACHE_MAXSIZE: «the maximum is 4294967296 (4 GiB)».
pub const CUDA_CACHE_LIMIT: u64 = 4 << 30;

/// The bytes a JIT cache needs to hold every kernel of `kernels` compiled for one card: the size of those files. The
/// files hold the kernels for every architecture (PTX and SASS), what the driver compiles for one card is less.
pub fn jit_cache_bytes(kernels: &[std::path::PathBuf]) -> u64 {
    kernels.iter().filter_map(|k| std::fs::metadata(k).ok()).map(|m| m.len()).sum::<u64>().min(CUDA_CACHE_LIMIT)
}

/// Where the CUDA driver keeps what it compiles for this card from the PTX of `kernels` (a card without SASS of its
/// own): the folder `dir` of this program only (made here with its parents), large enough for all of them (`jit_cache_bytes`). No kernel file
/// found: the size stays the driver's own.
pub fn jit_cache<'a>(cmd: &'a mut std::process::Command, dir: &std::path::Path, kernels: &[std::path::PathBuf]) -> &'a mut std::process::Command {
    // the driver makes only the last level of its cache path: with `cuda-cache` missing it caches nothing
    let _ = std::fs::create_dir_all(dir);
    cmd.env("CUDA_CACHE_PATH", dir);
    match jit_cache_bytes(kernels) {
        0 => cmd,
        bytes => cmd.env("CUDA_CACHE_MAXSIZE", bytes.to_string()),
    }
}

#[cfg(test)]
mod tests {
    /// One path for every child: no crate of the workspace makes a `Command` of its own, so none can forget the flag.
    #[test]
    fn every_child_process_starts_here() {
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut found = Vec::new();
        let mut dirs = vec![crates.clone()];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if !path.ends_with("target") && !path.ends_with("spawn") {
                        dirs.push(path);
                    }
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let text = std::fs::read_to_string(&path).unwrap_or_default();
                    for (n, line) in text.lines().enumerate() {
                        if line.contains("Command::new(") {
                            found.push(format!("{}:{}", path.strip_prefix(&crates).unwrap().display(), n + 1));
                        }
                    }
                }
            }
        }
        assert!(found.is_empty(), "start these through spawn::command: {found:#?}");
    }

    /// A card without SASS of its own gets the PTX compiled by the driver. The cache of that program is its own folder
    /// and is as large as the files that hold its kernels, never above CUDA's own bound, so nothing compiled is
    /// evicted or refused and the next start finds it.
    #[test]
    fn the_jit_cache_is_a_folder_of_its_own_as_large_as_the_kernels() {
        let dir = std::env::temp_dir().join(format!("spawn-jit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("ggml-cuda.dll"), dir.join("more-kernels.dll"));
        std::fs::write(&a, [0u8; 1234]).unwrap();
        std::fs::write(&b, [0u8; 66]).unwrap();
        let mut cmd = super::command("cmd");
        super::jit_cache(&mut cmd, &dir.join("cache"), &[a.clone(), b, dir.join("absent.dll")]);
        let envs: Vec<_> = cmd.get_envs().map(|(k, v)| (k.to_owned(), v.map(|v| v.to_owned()))).collect();
        assert!(envs.contains(&("CUDA_CACHE_PATH".into(), Some(dir.join("cache").into_os_string()))));
        assert!(envs.contains(&("CUDA_CACHE_MAXSIZE".into(), Some("1300".into()))), "{envs:?}");
        assert_eq!(super::jit_cache_bytes(&[]), 0);
        let mut none = super::command("cmd");
        super::jit_cache(&mut none, &dir.join("cache"), &[dir.join("absent.dll")]);
        assert!(!none.get_envs().any(|(k, _)| k == "CUDA_CACHE_MAXSIZE"), "no kernels found: the driver's own size");
        assert_eq!(super::CUDA_CACHE_LIMIT, 4_294_967_296);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The driver makes its cache folder only one level deep: where `state/cuda-cache` does not exist yet, it writes
    /// nothing and every start compiles the kernels again (an RTX 2060 journal: cache 0 bytes before and after, a
    /// warm-up of 27 s at each load). The folder is made, with its parents, before the program starts.
    #[test]
    fn the_jit_cache_folder_exists_with_its_parents_before_the_program_starts() {
        let dir = std::env::temp_dir().join(format!("spawn-jit-made-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = dir.join("cuda-cache").join("whisper");
        super::jit_cache(&mut super::command("cmd"), &cache, &[]);
        assert!(cache.is_dir(), "the nested folder is there for the driver");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_flag_is_the_one_windows_names() {
        assert_eq!(super::CREATE_NO_WINDOW, 0x0800_0000);
        assert_eq!(super::command("cmd").get_program(), "cmd");
    }
}
