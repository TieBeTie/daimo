//! daimo-dist <out folder> [build folder]: the folder a user gets, see the dist library.
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    if args.get(1).map(String::as_str) == Some("--manifest") {
        // the models of the user, as voice/catalog.json: each file with its size and SHA-256
        let voice = repo.join("voice");
        // the files no author publishes in this form are files of our release, named by their path
        let base = args.get(2).cloned().unwrap_or_else(|| "https://github.com/TieBeTie/daimo/releases/download/models-v1/".into());
        // the catalog keeps its rows: only its files are measured again, those of the models and of its modes
        let path = voice.join("catalog.json");
        let mut catalog: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let modes: Vec<String> = catalog["modes"].as_array().into_iter().flatten().filter_map(|m| m["files"].as_str().map(String::from)).collect();
        let folders: Vec<&str> = MODELS.iter().copied().chain(modes.iter().map(String::as_str)).collect();
        match models::describe(&voice, &folders, &base) {
            Ok(mut m) => {
                // WeSpeaker lies beside CAM++ from an earlier test and is not read by the program
                m.files.retain(|e| !e.path.contains("wespeaker") && shipped(&e.path));
                m.files.retain(|e| !e.path.starts_with("models/smart-turn-v3/") || e.path == SMART_TURN);
                for e in &mut m.files {
                    let ours = format!("{}{}", m.base_url, asset_name(&e.path));
                    e.url = Some(SOURCES.iter().find(|(prefix, _)| e.path.starts_with(prefix)).map_or(ours, |(prefix, at)| format!("{at}{}", &e.path[prefix.len()..])));
                }
                let n = m.files.len();
                catalog["base_url"] = serde_json::Value::String(m.base_url);
                catalog["files"] = serde_json::to_value(&m.files).unwrap();
                std::fs::write(&path, serde_json::to_string_pretty(&catalog).unwrap() + "\n").unwrap();
                println!("{n} files in voice/catalog.json");
            }
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        return;
    }
    if args.get(1).map(String::as_str) == Some("--release") {
        // daimo-dist --release <folder of builds> <out>: the three builds, each assembled and zipped as daimo-<level>.zip
        let (Some(builds), Some(out)) = (args.get(2), args.get(3)) else {
            eprintln!("usage: daimo-dist --release <folder of builds> <out folder> [level] [--public]");
            std::process::exit(2);
        };
        let level = args.iter().skip(4).find(|arg| !arg.starts_with("--")).map(String::as_str);
        let public = args.iter().skip(4).any(|arg| arg == "--public");
        if let Err(e) = release(&repo, std::path::Path::new(builds), std::path::Path::new(out), level, public) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    let Some(out) = args.get(1) else {
        eprintln!("usage: daimo-dist <out folder> [build folder, core/target/release by default]");
        std::process::exit(2);
    };
    let build = args.get(2).map(std::path::PathBuf::from).unwrap_or_else(|| repo.join("core/target/release"));
    match dist::assemble(&dist::Layout { repo, build, system: system32() }, std::path::Path::new(out)) {
        Ok(n) => println!("{n} files in {out}"),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}

/// The folders of models a user fetches at first start (the speech detector is small and ships in the folder). Parakeet
/// is back: one build for everyone, as the author recognises (2026-12-06); it was left out on 2026-11-24.
const MODELS: [&str; 7] = [
    PARAKEET,
    "models/smart-turn-v3",
    "models/whisper-cpp",
    "models/silero-v5-ru",
    "models/speaker",
    "models/phonon-31m-en",
    "models/dtln_aec",
];

const SMART_TURN: &str = "models/smart-turn-v3/smart-turn-v3.2-cpu.onnx";

const PARAKEET: &str = "models/parakeet-tdt-0.6b-v3-int8";

/// Whether a file of the model folders goes into voice/catalog.json: the dequantized copy of the Parakeet encoder lies
/// beside its int8 one on the author's machine and is never read by the program.
fn shipped(path: &str) -> bool {
    !path.ends_with(".dequantize.onnx")
}

/// Files their authors publish, fetched from them and not from us: the prefix of the path in voice/ and the address
/// it stands for. The SHA-256 of the Parakeet encoder and of Whisper matched the authors' pages on 2026-11-22; the
/// others are checked by their hash when fetched, and a file that differs is refused.
const SOURCES: [(&str, &str); 6] = [
    ("models/parakeet-tdt-0.6b-v3-int8/config.json", "https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx/resolve/main/config.json"),
    ("models/parakeet-tdt-0.6b-v3-int8/decoder_joint-model.int8.onnx", "https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx/resolve/main/decoder_joint-model.int8.onnx"),
    ("models/parakeet-tdt-0.6b-v3-int8/encoder-model.int8.onnx", "https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx/resolve/main/encoder-model.int8.onnx"),
    ("models/parakeet-tdt-0.6b-v3-int8/nemo128.onnx", "https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx/resolve/main/nemo128.onnx"),
    (SMART_TURN, "https://huggingface.co/pipecat-ai/smart-turn-v3/resolve/f766f81d3cfdf7737ac64aad813d91bbfd56bf93/smart-turn-v3.2-cpu.onnx"),
    ("models/whisper-cpp/ggml-large-v3-turbo.bin", "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo.bin"),
];

/// Builds the program for each level in its own folder under `builds`, assembles the folder of a user from each
/// and zips it to `out`/daimo-<level>.zip (tar of Windows writes zip).
fn release(repo: &std::path::Path, builds: &std::path::Path, out: &std::path::Path, only: Option<&str>, public: bool) -> Result<(), String> {
    let core = repo.join("core");
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    for level in dist::LEVELS.into_iter().filter(|l| only.is_none_or(|o| o == *l)) {
        let (flags, target) = dist::build_of(level, builds);
        println!("building {level} in {}", target.display());
        let mut cargo = hidden("cargo");
        // Target-specific flags stay out of build scripts running on the build machine.
        cargo.args(["build", "--release", "-p", "app", "--bins", "--target", TRIPLE, "--target-dir"]).arg(&target);
        cargo.args(["--features", dist::FEATURES]);
        let ok = cargo
            .env("RUSTFLAGS", &flags)
            .current_dir(&core)
            .status()
            .map_err(|e| format!("cargo: {e}"))?;
        if !ok.success() {
            return Err(format!("the build of {level} failed"));
        }
        let folder = out.join(format!("{}-{level}", spawn::names::FOLDER));
        let _ = std::fs::remove_dir_all(&folder);
        let layout = dist::Layout { repo: repo.to_path_buf(), build: target.join(TRIPLE).join("release"), system: system32() };
        let program = folder.join(spawn::names::FOLDER);
        let n = if public { dist::assemble_public(&layout, &program)? } else { dist::assemble(&layout, &program)? };
        // the plugins Daimo shows and selects with, installed by «Мастер» with the person's yes (app plugins.rs)
        ship_plugins(repo, &folder.join(spawn::names::FOLDER).join("voice").join("plugins"))?;
        // the build of this folder, read by Daimo to fetch the zip of its own build when it updates itself (app update.rs)
        std::fs::write(folder.join(spawn::names::FOLDER).join("level.txt"), level).map_err(|e| e.to_string())?;
        // the terms of use beside the program: all rights reserved (LICENSE at the root of the repository)
        std::fs::copy(repo.join("LICENSE"), folder.join(spawn::names::FOLDER).join("LICENSE.txt")).map_err(|e| format!("LICENSE: {e}"))?;
        // the launcher in the release, in bin (an installer of 0.1.3–0.1.6 runs as Tutor\tutor-setup.exe while it
        // unpacks over the program, and could not write that file): Daimo puts it in place of an old one before it unpacks a new version beside
        // (the installers of the first versions know no --stage); it is the daimo-setup built beside this daimo-dist
        let setup = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name(spawn::names::LAUNCHER);
        if setup.is_file() {
            std::fs::copy(&setup, folder.join(spawn::names::FOLDER).join("bin").join(spawn::names::LAUNCHER)).map_err(|e| format!("daimo-setup: {e}"))?;
        }
        let zip = out.join(spawn::names::zip(level));
        let _ = std::fs::remove_file(&zip);
        // the tar of Windows (bsdtar) writes zip; another tar first on PATH, as Git's, would not
        let tar = std::path::Path::new(&std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())).join(r"System32\tar.exe");
        let ok = hidden(&tar.to_string_lossy())
            .args(["-a", "-c", "-f"])
            .arg(&zip)
            .arg("-C")
            .arg(&folder)
            .arg(spawn::names::FOLDER)
            .status()
            .map_err(|e| format!("tar: {e}"))?;
        if !ok.success() {
            return Err(format!("the zip of {level} failed"));
        }
        println!("{level}: {n} files, {}", zip.display());
    }
    Ok(())
}

/// The plugins into voice\plugins of a release: the plugin of Obsidian as its files (obsidian\), the extension of
/// Cursor and VS Code packed as a .vsix (a zip with its manifest), which their --install-extension takes, and as its
/// files (cursor\), which update an installed one.
fn ship_plugins(repo: &std::path::Path, dest: &std::path::Path) -> Result<(), String> {
    let code = |p: &std::path::Path| {
        let n = p.file_name().unwrap_or_default().to_string_lossy().to_string();
        (n.ends_with(".js") && !n.ends_with(".test.js")) || n == "manifest.json" || n == "styles.css" || n == "package.json"
    };
    let copy_code = |from: &std::path::Path, to: &std::path::Path| -> Result<(), String> {
        std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
        for e in std::fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))?.flatten() {
            if e.path().is_file() && code(&e.path()) {
                std::fs::copy(e.path(), to.join(e.file_name())).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    };
    copy_code(&repo.join("obsidian-plugin"), &dest.join("obsidian"))?;
    // the extension unpacked as well: Daimo copies it over an installed one at each start (app plugin_update.rs)
    copy_code(&repo.join("cursor-extension"), &dest.join("cursor"))?;
    // the extension: its files under extension\, the manifest and the content types beside
    let package: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(repo.join("cursor-extension/package.json")).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let build = dest.join(".vsix");
    let _ = std::fs::remove_dir_all(&build);
    copy_code(&repo.join("cursor-extension"), &build.join("extension"))?;
    std::fs::write(build.join("extension.vsixmanifest"), vsix_manifest(&package)).map_err(|e| e.to_string())?;
    std::fs::write(build.join("[Content_Types].xml"), CONTENT_TYPES).map_err(|e| e.to_string())?;
    let zip = dest.join("active-tab-reporter.zip");
    let tar = std::path::Path::new(&std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())).join(r"System32\tar.exe");
    let ok = hidden(&tar.to_string_lossy())
        .args(["-a", "-c", "-f"])
        .arg(&zip)
        .arg("-C")
        .arg(&build)
        .args(["extension.vsixmanifest", "[Content_Types].xml", "extension"])
        .status()
        .map_err(|e| e.to_string())?;
    if !ok.success() {
        return Err("the extension did not pack".into());
    }
    std::fs::rename(&zip, dest.join("active-tab-reporter.vsix")).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&build);
    Ok(())
}

const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="utf-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension=".json" ContentType="application/json"/><Default Extension=".vsixmanifest" ContentType="text/xml"/><Default Extension=".js" ContentType="application/javascript"/></Types>"#;

/// The manifest of the extension's .vsix, from its package.json.
fn vsix_manifest(p: &serde_json::Value) -> String {
    let s = |k: &str| p[k].as_str().unwrap_or("").to_string();
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<PackageManifest Version="2.0.0" xmlns="http://schemas.microsoft.com/developer/vsx-schema/2011" xmlns:d="http://schemas.microsoft.com/developer/vsx-schema-design/2011">
  <Metadata>
    <Identity Language="en-US" Id="{name}" Version="{version}" Publisher="{publisher}" />
    <DisplayName>{display}</DisplayName>
    <Description xml:space="preserve">Daimo: shows and selects the place it explains.</Description>
    <Properties>
      <Property Id="Microsoft.VisualStudio.Code.Engine" Value="{engine}" />
      <Property Id="Microsoft.VisualStudio.Code.ExtensionKind" Value="workspace" />
      <Property Id="Microsoft.VisualStudio.Code.ExecutesCode" Value="true" />
    </Properties>
  </Metadata>
  <Installation><InstallationTarget Id="Microsoft.VisualStudio.Code"/></Installation>
  <Dependencies/>
  <Assets><Asset Type="Microsoft.VisualStudio.Code.Manifest" Path="extension/package.json" Addressable="true" /></Assets>
</PackageManifest>
"#,
        name = s("name"),
        version = s("version"),
        publisher = s("publisher"),
        display = s("displayName"),
        engine = p["engines"]["vscode"].as_str().unwrap_or("^1.80.0"),
    )
}

/// A release holds files, not folders: models/silero-v5-ru/acoustic.safetensors is models--silero-v5-ru--acoustic.safetensors.
fn asset_name(path: &str) -> String {
    path.replace('/', "--")
}

/// A command without a console window of its own: a build run in the background flashed one for each cargo and
/// tar (the «dark windows every ten minutes», 2026-11-25).
fn hidden(program: &str) -> std::process::Command {
    let mut c = spawn::command(program);
    c
}

/// The machine the builds are for: 64-bit Windows with the MSVC runtime.
const TRIPLE: &str = "x86_64-pc-windows-msvc";

/// The folder of the Visual C++ runtime of this machine.
fn system32() -> std::path::PathBuf {
    std::path::Path::new(&std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())).join("System32")
}

#[cfg(test)]
mod model_tests {
    /// One build for everyone (author, 2026-12-06): Parakeet is fetched from its author again, its int8 files only.
    #[test]
    fn the_release_fetches_parakeet_without_its_dequantized_copy() {
        assert!(super::MODELS.contains(&super::PARAKEET));
        assert!(super::shipped("models/parakeet-tdt-0.6b-v3-int8/encoder-model.int8.onnx"));
        assert!(!super::shipped("models/parakeet-tdt-0.6b-v3-int8/encoder-model.dequantize.onnx"), "650 MB the program never reads");
        let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let manifest = std::fs::read_to_string(repo.join("voice/catalog.json")).unwrap();
        for f in ["config.json", "decoder_joint-model.int8.onnx", "encoder-model.int8.onnx", "nemo128.onnx", "vocab.txt"] {
            assert!(manifest.contains(&format!("\"models/parakeet-tdt-0.6b-v3-int8/{f}\"")), "{f} in voice/catalog.json");
        }
        assert!(!manifest.contains("dequantize"));
    }
}

#[cfg(test)]
mod plugin_tests {
    #[test]
    fn a_release_carries_the_obsidian_plugin_and_the_extension_packed_for_install() {
        let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let d = tempfile::tempdir().unwrap();
        super::ship_plugins(&repo, d.path()).unwrap();
        assert!(d.path().join("obsidian/main.js").is_file() && d.path().join("obsidian/manifest.json").is_file());
        assert!(!d.path().join("obsidian/main.test.js").exists() && !d.path().join("obsidian/pointer.test.js").exists(), "no tests in a release");
        let vsix = d.path().join("active-tab-reporter.vsix");
        let tar = std::path::Path::new(&std::env::var("SystemRoot").unwrap()).join("System32").join("tar.exe");
        let list = spawn::command(tar).arg("-tf").arg(&vsix).output().unwrap();
        let list = String::from_utf8_lossy(&list.stdout);
        for f in ["extension.vsixmanifest", "[Content_Types].xml", "extension/package.json", "extension/extension.js"] {
            assert!(list.lines().any(|l| l.trim_end_matches('/') == f), "{f} in the vsix: {list}");
        }
        assert!(!d.path().join(".vsix").exists(), "the folder it was packed from is gone");
        // Daimo updates the installed plugins from these folders at each start (app plugin_update.rs): the extension's
        // code lies unpacked too, and the reload helper travels with both
        for f in ["obsidian/reload.js", "cursor/extension.js", "cursor/reload.js", "cursor/package.json", "cursor/context.js"] {
            assert!(d.path().join(f).is_file(), "{f} in a release");
        }
        assert!(!d.path().join("cursor/reload.test.js").exists(), "no tests in a release");
    }
}
