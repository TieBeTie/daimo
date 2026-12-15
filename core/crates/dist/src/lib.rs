//! The folder a user gets: the program, its libraries and what it reads, from the repository and a build, with
//! nothing of the author's (memory, talks, recordings, logs). Models are not here: they are fetched at first start.

use std::path::{Path, PathBuf};

/// Where the parts come from: the repository and the folder of a build (core/target/release).
pub struct Layout {
    pub repo: PathBuf,
    pub build: PathBuf,
    /// where the Visual C++ runtime of this machine lies (C:WindowsSystem32)
    pub system: PathBuf,
}

/// The Visual C++ runtime the libraries of the program (onnxruntime, OpenVINO, whisper.cpp) are linked against. A clean
/// Windows has none of it (VCRUNTIME140.dll was not found, Windows Sandbox 2026-11-24), and installing the
/// redistributable needs administrator rights, so the files lie beside each program, as Microsoft allows.
pub const VC_RUNTIME: [&str; 8] = [
    "vcruntime140.dll",
    "vcruntime140_1.dll",
    "msvcp140.dll",
    "msvcp140_1.dll",
    "msvcp140_2.dll",
    "msvcp140_atomic_wait.dll",
    "concrt140.dll",
    "vcomp140.dll",
];
/// The folders of programs that load them: the tutor's own and whisper-server's.
const RUNTIME_BESIDE: [&str; 2] = ["bin", "voice/models/whisper-cpp/bin/Release"];

/// The programs of a build that go to the user; the libraries (*.dll) beside them go too.
const PROGRAMS: [&str; 2] = ["tutor-core.exe", "tutor-browser-host.exe"];
/// What the program reads from voice/, files and whole folders.
const VOICE_FILES: [&str; 4] = ["actions.json", "config.json", "catalog.json", "wait_phrases.json"];
const VOICE_FOLDERS: [&str; 4] = ["grammar", "phrases", "prompts", "sounds"];
/// The browser extension, loaded unpacked by the person with «Мастер» (no store entry): its scripts and manifest, not
/// its tests and not the host manifest of the author's machine (Daimo writes its own, app/src/extension.rs).
const EXTENSION: &str = "browser-extension";
const EXTENSION_LEFT_OUT: [&str; 2] = [".test.js", "native-host.json"];
/// Inside those folders, what is made on the author's machine and not shipped.
const NOT_SHIPPED: [&str; 2] = ["cache", "ss2"];

/// What goes where: each file's source and its path in the folder of the user.
pub fn plan(l: &Layout) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let mut out = Vec::new();
    for p in PROGRAMS {
        let src = l.build.join(p);
        if !src.is_file() {
            return Err(format!("{} is not built: cargo build --release", src.display()));
        }
        out.push((src, Path::new("bin").join(p)));
    }
    let libs = std::fs::read_dir(&l.build).map_err(|e| format!("{}: {e}", l.build.display()))?;
    for e in libs.flatten() {
        let path = e.path();
        if path.extension().is_some_and(|x| x.eq_ignore_ascii_case("dll")) {
            out.push((path.clone(), Path::new("bin").join(e.file_name())));
        }
    }
    for dir in RUNTIME_BESIDE {
        for dll in VC_RUNTIME {
            let src = l.system.join(dll);
            if !src.is_file() {
                return Err(format!("{} is missing: install the Visual C++ redistributable on the build machine", src.display()));
            }
            out.push((src, Path::new(dir).join(dll)));
        }
    }
    let voice = l.repo.join("voice");
    for f in VOICE_FILES {
        let src = voice.join(f);
        if !src.is_file() {
            return Err(format!("{} is missing", src.display()));
        }
        out.push((src, Path::new("voice").join(f)));
    }
    for folder in VOICE_FOLDERS {
        walk(&voice.join(folder), &Path::new("voice").join(folder), &mut out)?;
    }
    let extension = l.repo.join(EXTENSION);
    for e in std::fs::read_dir(&extension).map_err(|e| format!("{}: {e}", extension.display()))?.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if e.path().is_file() && !EXTENSION_LEFT_OUT.iter().any(|left| name.ends_with(left)) {
            out.push((e.path(), Path::new(EXTENSION).join(&name)));
        }
    }
    // what Python packages brought to the author's machine, put where the program looks first (config::first_there)
    let site = voice.join(".venv/Lib/site-packages");
    // OpenVINO, which the Parakeet encoder links at run time: Parakeet recognises in every build (author, 2026-12-06)
    walk(&site.join("openvino/libs"), Path::new("bin/openvino"), &mut out)?;
    for (src, dst) in [
        ("ai_edge_litert/libLiteRt.dll", "bin/libLiteRt.dll"),
        ("faster_whisper/assets/silero_vad_v6.onnx", "voice/models/silero_vad_v6.onnx"),
    ] {
        let src = site.join(src);
        if !src.is_file() {
            return Err(format!("{} is missing", src.display()));
        }
        out.push((src, PathBuf::from(dst)));
    }
    Ok(out)
}

fn walk(dir: &Path, to: &Path, out: &mut Vec<(PathBuf, PathBuf)>) -> Result<(), String> {
    for e in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?.flatten() {
        let (path, name) = (e.path(), e.file_name());
        if path.is_dir() {
            if !NOT_SHIPPED.iter().any(|n| name == *n) {
                walk(&path, &to.join(&name), out)?;
            }
        } else {
            out.push((path, to.join(name)));
        }
    }
    Ok(())
}

/// Writes the folder of the user at `out` and says how many files it holds.
pub fn assemble(l: &Layout, out: &Path) -> Result<usize, String> {
    assemble_files(l, out, false)
}

pub fn assemble_public(l: &Layout, out: &Path) -> Result<usize, String> {
    assemble_files(l, out, true)
}

fn assemble_files(l: &Layout, out: &Path, public: bool) -> Result<usize, String> {
    let mut files = plan(l)?;
    if public {
        files.retain(|(_, rel)| {
            !rel.starts_with("voice/prompts") || !rel.file_name().and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("demo") || name.starts_with("director"))
        });
    }
    for (src, rel) in &files {
        let dst = out.join(rel);
        if let Some(dir) = dst.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        if public && rel == Path::new("voice/config.json") {
            let text = std::fs::read_to_string(src).map_err(|e| e.to_string())?;
            std::fs::write(&dst, public_config(&text)?).map_err(|e| e.to_string())?;
        } else {
            std::fs::copy(src, &dst).map_err(|e| format!("{} -> {}: {e}", src.display(), dst.display()))?;
        }
    }
    Ok(files.len())
}

fn public_config(text: &str) -> Result<String, String> {
    // the receiver of the journals and its one code stay: every build sends by the person's `share` (author, 2026-11-28)
    let mut config: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    config["record_input"] = false.into();
    // the book of complaints stays as the standard config has it: on for the testers too (author, 2026-12-01)
    serde_json::to_string_pretty(&config).map(|text| text + "\n").map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn the_public_package_keeps_the_receiver_but_leaves_out_recordings_and_private_prompts() {
        let (d, l) = fake();
        fs::write(l.repo.join("voice/config.json"), r#"{"invite":"release-code","logs_url":"https://example.org/receiver","record_input":true,"complaint_book":true,"locale":"ru"}"#).unwrap();
        fs::write(l.repo.join("voice/prompts/demo-script3.md"), "private demo").unwrap();
        let out = d.path().join("public");
        assemble_public(&l, &out).unwrap();
        let config: serde_json::Value = serde_json::from_str(&fs::read_to_string(out.join("voice/config.json")).unwrap()).unwrap();
        assert_eq!(config, serde_json::json!({"invite":"release-code","logs_url":"https://example.org/receiver","record_input":false,"complaint_book":true,"locale":"ru"}),
            "the complaint book is on for the testers too (author, 2026-12-01)");
        assert!(!out.join("voice/prompts/demo-script3.md").exists());
        assert!(out.join("voice/prompts/assistant.txt").is_file());
    }

    /// A repository and a build of the shape the real ones have, with personal files beside.
    fn fake() -> (tempfile::TempDir, Layout) {
        let d = tempfile::tempdir().unwrap();
        let (repo, build) = (d.path().join("repo"), d.path().join("repo/core/target/release"));
        for f in [
            "voice/config.json",
            "voice/actions.json",
            "voice/catalog.json",
            "voice/wait_phrases.json",
            "voice/prompts/assistant.txt",
            "voice/grammar/assistant.md",
            "voice/phrases/ru.json",
            "voice/sounds/sent.wav",
            "voice/sounds/cache/x.wav",
            "voice/memory/last_day.txt",
            "voice/sessions/2026-11-21.jsonl",
            "voice/recordings/a.wav",
            "voice/test-audio/p1.wav",
            "voice/core.log",
            "core/target/release/tutor-core.exe",
            "core/target/release/tutor-core.old2.exe",
            "core/target/release/tutor-browser-host.exe",
            "core/target/release/onnxruntime_providers_cuda.dll",
            "voice/.venv/Lib/site-packages/openvino/libs/openvino.dll",
            "voice/.venv/Lib/site-packages/openvino/libs/plugins.xml",
            "voice/.venv/Lib/site-packages/ai_edge_litert/libLiteRt.dll",
            "voice/.venv/Lib/site-packages/faster_whisper/assets/silero_vad_v6.onnx",
            "voice/.venv/Lib/site-packages/torch/lib/huge.dll",
            "browser-extension/manifest.json",
            "browser-extension/background.js",
            "browser-extension/tabs.js",
            "browser-extension/tabs.test.js",
            "browser-extension/native-host.json",
        ] {
            let p = repo.join(f);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, f).unwrap();
        }
        let system = d.path().join("System32");
        fs::create_dir_all(&system).unwrap();
        for f in VC_RUNTIME {
            fs::write(system.join(f), f).unwrap();
        }
        (d, Layout { repo, build, system })
    }

    fn dsts(p: &[(PathBuf, PathBuf)]) -> Vec<String> {
        let mut v: Vec<String> = p.iter().map(|(_, d)| d.to_string_lossy().replace('\\', "/")).collect();
        v.sort();
        v
    }

    #[test]
    fn the_folder_holds_the_program_and_what_it_reads_and_nothing_of_the_author() {
        let (_d, l) = fake();
        assert_eq!(
            dsts(&plan(&l).unwrap()).into_iter().filter(|p| !VC_RUNTIME.iter().any(|r| p.ends_with(r))).collect::<Vec<_>>(),
            [
                "bin/libLiteRt.dll",
                "bin/onnxruntime_providers_cuda.dll",
                "bin/openvino/openvino.dll",
                "bin/openvino/plugins.xml",
                "bin/tutor-browser-host.exe",
                "bin/tutor-core.exe",
                "browser-extension/background.js",
                "browser-extension/manifest.json",
                "browser-extension/tabs.js",
                "voice/actions.json",
                "voice/catalog.json",
                "voice/config.json",
                "voice/grammar/assistant.md",
                "voice/models/silero_vad_v6.onnx",
                "voice/phrases/ru.json",
                "voice/prompts/assistant.txt",
                "voice/sounds/sent.wav",
                "voice/wait_phrases.json",
            ]
        );
    }

    #[test]
    fn openvino_is_shipped_for_parakeet() {
        let (_d, l) = fake();
        let shipped = dsts(&plan(&l).unwrap());
        for f in ["bin/openvino/openvino.dll", "bin/openvino/plugins.xml"] {
            assert!(shipped.iter().any(|p| p == f), "{f}: Parakeet recognises in every build (author, 2026-12-06)");
        }
    }

    #[test]
    fn the_visual_c_runtime_lies_beside_each_program_that_needs_it() {
        let (_d, l) = fake();
        let d = dsts(&plan(&l).unwrap());
        for dll in ["vcruntime140.dll", "msvcp140.dll"] {
            assert!(d.contains(&format!("bin/{dll}")), "beside tutor-core and the libraries it loads: {dll}");
            assert!(d.contains(&format!("voice/models/whisper-cpp/bin/Release/{dll}")), "beside whisper-server: {dll}");
        }
    }

    #[test]
    fn a_build_without_the_program_is_refused_by_name() {
        let (_d, l) = fake();
        fs::remove_file(l.build.join("tutor-core.exe")).unwrap();
        let e = plan(&l).unwrap_err();
        assert!(e.contains("tutor-core.exe"), "{e}");
    }

    #[test]
    fn the_folder_is_written_where_asked() {
        let (d, l) = fake();
        let out = d.path().join("Tutor");
        assert_eq!(assemble(&l, &out).unwrap(), 18 + 2 * VC_RUNTIME.len(), "the runtime beside the tutor and beside whisper-server, the extension");
        assert!(out.join("browser-extension/manifest.json").is_file() && !out.join("browser-extension/native-host.json").exists());
        assert_eq!(fs::read_to_string(out.join("voice/config.json")).unwrap(), "voice/config.json");
        assert!(out.join("bin/tutor-core.exe").is_file());
    }
}

/// The builds of a release, one per processor level (setup::Level names the same): x86-64 everywhere, v3 with AVX2,
/// v4 with AVX-512. Each has its own folder of build, so that they do not overwrite one another.
/// The features of every build, the public one and the author's (author, 2026-12-06: one build for everyone): the
/// debugging tools (record_input, the likeness of the voice in the journal), what of it is kept and sent being the
/// choice in the tour (share), and Zoey on the NVIDIA card (cuda; building needs CUDA_PATH and the MSVC compiler, the
/// program runs without them).
pub const FEATURES: &str = "debug,cuda";

pub const LEVELS: [&str; 3] = ["x86-64", "x86-64-v3", "x86-64-v4"];

/// What `cargo build` is run with for a level: its RUSTFLAGS and its target folder under `root`.
pub fn build_of(level: &str, root: &Path) -> (String, PathBuf) {
    (format!("-C target-cpu={level}"), root.join(format!("target-{level}")))
}

#[cfg(test)]
mod build_tests {
    use super::*;

    #[test]
    fn each_level_is_built_for_its_processors_in_its_own_folder() {
        let (flags, dir) = build_of("x86-64-v3", Path::new("D:/tutor-build"));
        assert_eq!(
            flags,
            "-C target-cpu=x86-64-v3",
            "RUSTFLAGS overrides the native build of .cargo/config.toml; the C runtime is not linked in (onnxruntime links it dynamically, link.exe fails with +crt-static): VC_RUNTIME lies beside instead"
        );
        assert_eq!(dir, Path::new("D:/tutor-build/target-x86-64-v3"));
        assert_eq!(LEVELS.len(), 3);
    }

    /// One build for everyone (author, 2026-12-06): the debugging tools, what they keep and send set by the answer in
    /// the tour (share), and Zoey on the NVIDIA card where its CUDA libraries are (the processor elsewhere).
    #[test]
    fn every_build_has_the_debugging_tools_and_zoey_on_the_card() {
        assert_eq!(FEATURES, "debug,cuda");
    }
}
