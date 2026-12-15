//! The installer of a tester: which build fits this processor, where the program goes, what it fetches.

pub mod install;
pub mod tray_icon;
pub mod menu_ui;
pub mod ui;
pub mod wizard;
pub mod versions;

/// The builds made of the program, from the oldest processors to the newest: x86-64 runs everywhere, v3 needs AVX2,
/// FMA and BMI2 (Intel Haswell 2013, AMD Zen), v4 needs AVX-512 (some Intel, AMD Zen 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    X86_64,
    V3,
    V4,
}

impl Level {
    /// The name of its build, as the release names its zip: tutor-<name>.zip.
    pub fn name(self) -> &'static str {
        match self {
            Level::X86_64 => "x86-64",
            Level::V3 => "x86-64-v3",
            Level::V4 => "x86-64-v4",
        }
    }
}

/// The best build this processor runs, from the features it has (`has("avx2")` and so on).
pub fn level(has: &dyn Fn(&str) -> bool) -> Level {
    let all = |fs: &[&str]| fs.iter().all(|f| has(f));
    let v3 = ["avx", "avx2", "bmi1", "bmi2", "fma", "lzcnt", "movbe", "f16c"];
    let v4 = ["avx512f", "avx512bw", "avx512cd", "avx512dq", "avx512vl"];
    if all(&v3) && all(&v4) {
        Level::V4
    } else if all(&v3) {
        Level::V3
    } else {
        Level::X86_64
    }
}

/// This processor's level.
pub fn this_level() -> Level {
    #[cfg(target_arch = "x86_64")]
    {
        level(&|f| match f {
            "avx" => std::arch::is_x86_feature_detected!("avx"),
            "avx2" => std::arch::is_x86_feature_detected!("avx2"),
            "bmi1" => std::arch::is_x86_feature_detected!("bmi1"),
            "bmi2" => std::arch::is_x86_feature_detected!("bmi2"),
            "fma" => std::arch::is_x86_feature_detected!("fma"),
            "lzcnt" => std::arch::is_x86_feature_detected!("lzcnt"),
            "movbe" => std::arch::is_x86_feature_detected!("movbe"),
            "f16c" => std::arch::is_x86_feature_detected!("f16c"),
            "avx512f" => std::arch::is_x86_feature_detected!("avx512f"),
            "avx512bw" => std::arch::is_x86_feature_detected!("avx512bw"),
            "avx512cd" => std::arch::is_x86_feature_detected!("avx512cd"),
            "avx512dq" => std::arch::is_x86_feature_detected!("avx512dq"),
            "avx512vl" => std::arch::is_x86_feature_detected!("avx512vl"),
            _ => false,
        })
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        Level::X86_64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_build_follows_the_features_of_the_processor() {
        let none = |_: &str| false;
        assert_eq!(level(&none), Level::X86_64, "an old processor: the build that runs everywhere");
        let avx2 = |f: &str| !f.starts_with("avx512");
        assert_eq!(level(&avx2), Level::V3);
        let all = |_: &str| true;
        assert_eq!(level(&all), Level::V4);
        let half = |f: &str| f != "fma";
        assert_eq!(level(&half), Level::X86_64, "v3 needs every one of its features");
    }

    #[test]
    fn this_processor_runs_at_least_the_common_build() {
        let l = this_level();
        eprintln!("this processor: {}", l.name());
        assert!(l >= Level::X86_64);
    }
}

/// Where the releases are: one zip of the program per level, and the models that are ours.
pub const RELEASES: &str = "https://github.com/TieBeTie/daimo/releases/latest/download/";

/// The zip of the program for a level.
pub fn program_url(level: Level) -> String {
    format!("{RELEASES}{}", spawn::names::zip(level.name()))
}

/// Where a user's program goes, its settings and its own data, as Windows keeps them for a program installed
/// without administrator rights (as VS Code and Discord): %LOCALAPPDATA%\Programs\Daimo, %APPDATA%\Daimo,
/// %LOCALAPPDATA%\Daimo. A folder Tutor that an installation up to 0.1.45 left in one of those places is used as it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Places {
    pub program: std::path::PathBuf,
    pub settings: std::path::PathBuf,
    pub data: std::path::PathBuf,
}

pub fn places(local: &std::path::Path, roaming: &std::path::Path) -> Places {
    use spawn::names::folder_in;
    Places { program: folder_in(&local.join("Programs")), settings: folder_in(roaming), data: folder_in(local) }
}

/// The same, with the folder the program goes into chosen by the user (it unpacks as Daimo inside it, and its models,
/// about 4 GB, lie inside the program), for those who keep heavy things off drive C:. Settings and data stay in the
/// profile: they are small.
pub fn places_in(chosen: Option<&std::path::Path>, local: &std::path::Path, roaming: &std::path::Path) -> Places {
    let mut p = places(local, roaming);
    if let Some(dir) = chosen {
        p.program = spawn::names::folder_in(dir);
    }
    p
}

/// The user's config after the installer asked for the folder of notes: the keys already there stay.
pub fn with_workspace(user_config: Option<&str>, workspace: &str) -> String {
    let mut v: serde_json::Value =
        user_config.and_then(|t| serde_json::from_str(t).ok()).unwrap_or_else(|| serde_json::json!({}));
    v["workspace"] = serde_json::Value::String(workspace.replace('\\', "/"));
    serde_json::to_string_pretty(&v).unwrap() + "\n"
}

#[cfg(test)]
mod install_tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn an_installation_made_before_the_rename_keeps_its_folders() {
        let d = tempfile::tempdir().unwrap();
        let (local, roaming) = (d.path().join("Local"), d.path().join("Roaming"));
        for old in [local.join("Programs").join("Tutor"), roaming.join("Tutor"), local.join("Tutor")] {
            std::fs::create_dir_all(old).unwrap();
        }
        let p = places(&local, &roaming);
        assert_eq!(p.program, local.join("Programs").join("Tutor"), "the program stays where its shortcuts point");
        assert_eq!(p.settings, roaming.join("Tutor"), "the person's settings are read where they are");
        assert_eq!(p.data, local.join("Tutor"), "and their chats");
        let other = d.path().join("Apps");
        std::fs::create_dir_all(other.join("Tutor")).unwrap();
        assert_eq!(places_in(Some(&other), &local, &roaming).program, other.join("Tutor"), "a chosen folder that holds the old one");
    }

    #[test]
    fn the_program_of_a_level_comes_from_the_latest_release() {
        assert_eq!(
            program_url(Level::V3),
            "https://github.com/TieBeTie/daimo/releases/latest/download/daimo-x86-64-v3.zip"
        );
    }

    #[test]
    fn the_program_settings_and_data_go_where_windows_keeps_them() {
        let p = places(Path::new("C:/Users/u/AppData/Local"), Path::new("C:/Users/u/AppData/Roaming"));
        assert_eq!(p.program, Path::new("C:/Users/u/AppData/Local/Programs/Daimo"));
        assert_eq!(p.settings, Path::new("C:/Users/u/AppData/Roaming/Daimo"));
        assert_eq!(p.data, Path::new("C:/Users/u/AppData/Local/Daimo"));
    }

    #[test]
    fn a_chosen_folder_takes_the_program_and_its_models_and_leaves_settings_and_data_in_the_profile() {
        let (local, roaming) = (Path::new("C:/Users/u/AppData/Local"), Path::new("C:/Users/u/AppData/Roaming"));
        let p = places_in(Some(Path::new("D:/Apps")), local, roaming);
        assert_eq!(p.program, Path::new("D:/Apps/Daimo"), "the zip unpacks as a folder Daimo inside the chosen one");
        assert_eq!(p.settings, Path::new("C:/Users/u/AppData/Roaming/Daimo"));
        assert_eq!(p.data, Path::new("C:/Users/u/AppData/Local/Daimo"));
        assert_eq!(places_in(None, local, roaming), places(local, roaming), "no choice: the usual place");
    }

    #[test]
    fn the_language_of_the_installer_is_the_language_of_the_tutor() {
        let v: serde_json::Value = serde_json::from_str(&with_locale(Some(r#"{"workspace": "D:/N"}"#), "ru")).unwrap();
        assert_eq!(v, serde_json::json!({"workspace": "D:/N", "locale": "ru"}), "Russian: the menu, the words and Baya");
    }

    #[test]
    fn the_folder_of_notes_is_written_into_the_users_config_and_keeps_the_rest() {
        let fresh: serde_json::Value = serde_json::from_str(&with_workspace(None, r"D:\Notes")).unwrap();
        assert_eq!(fresh, serde_json::json!({"workspace": "D:/Notes"}));
        let kept: serde_json::Value =
            serde_json::from_str(&with_workspace(Some(r#"{"rate_percent": 30}"#), "E:/Vault")).unwrap();
        assert_eq!(kept, serde_json::json!({"rate_percent": 30, "workspace": "E:/Vault"}));
    }
}

/// The user's config with the language the installer spoke ("ru", "en"): the tutor's menu, its words and its voice
/// (Baya or Zoey) follow it; the keys already there stay.
pub fn with_locale(user_config: Option<&str>, locale: &str) -> String {
    let mut v: serde_json::Value =
        user_config.and_then(|t| serde_json::from_str(t).ok()).unwrap_or_else(|| serde_json::json!({}));
    v["locale"] = serde_json::Value::String(locale.to_string());
    serde_json::to_string_pretty(&v).unwrap() + "\n"
}

/// Whether the person is Russian-speaking: the language of Windows, its formats, or a Russian keyboard.
#[cfg(windows)]
pub fn russian_person() -> bool {
    use windows_sys::Win32::Globalization::{GetUserDefaultLCID, GetUserDefaultUILanguage};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayoutList;
    const RU: u32 = 0x19;
    // SAFETY: plain queries; the list is as long as Windows says
    unsafe {
        if (GetUserDefaultUILanguage() as u32 & 0x3FF) == RU || (GetUserDefaultLCID() & 0x3FF) == RU {
            return true;
        }
        let n = GetKeyboardLayoutList(0, std::ptr::null_mut());
        let mut list = vec![std::ptr::null_mut(); n.max(0) as usize];
        GetKeyboardLayoutList(n, list.as_mut_ptr());
        list.iter().any(|h| (*h as usize & 0x3FF) as u32 == RU)
    }
}
