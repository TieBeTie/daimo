//! The interface sounds, as common.sound: config.json "sounds" maps an event to a file in voice/sounds (without
//! .wav), "sound_volume" and "sound_gain" scale it. The scaled copies the Python tutor made in sounds/cache are used;
//! a missing one is made here the same way.

use std::path::{Path, PathBuf};

use serde_json::Value;

pub struct Sounds {
    pub dir: PathBuf,
    pub config: PathBuf,
}

impl Sounds {
    /// The file to play for an event, at its volume, or None.
    pub fn file(&self, name: &str) -> Option<PathBuf> {
        let cfg: Value = crate::config::read(&self.config)?;
        let chosen = cfg["sounds"][name].as_str().unwrap_or(name);
        let mut path = self.dir.join(format!("{chosen}.wav"));
        if !path.is_file() {
            path = self.dir.join(format!("{name}.wav"));
        }
        if !path.is_file() {
            return None;
        }
        let gain = cfg["sound_volume"].as_f64().unwrap_or(0.3) * cfg["sound_gain"][name].as_f64().unwrap_or(1.0);
        let gain = (gain.min(1.0) * 100.0).round() / 100.0;
        if gain >= 0.99 {
            return Some(path);
        }
        let stem = path.file_stem()?.to_string_lossy().to_string();
        let out = self.dir.join("cache").join(format!("{stem}_{}.wav", (gain * 100.0) as i64));
        if !out.is_file() {
            scale(&path, &out, gain)?;
        }
        Some(out)
    }

    /// Plays it in the background; a missing file is silence.
    pub fn play(&self, name: &str) {
        if let Some(f) = self.file(name) {
            play_file(&f);
        }
    }
}

/// A copy of a 16-bit PCM WAV at another volume: the header as it is, the samples scaled.
fn scale(from: &Path, to: &Path, gain: f64) -> Option<()> {
    let mut b = std::fs::read(from).ok()?;
    let data = b.windows(4).position(|w| w == b"data")? + 8;
    for s in b[data..].chunks_exact_mut(2) {
        let x = (f64::from(i16::from_le_bytes([s[0], s[1]])) * gain).clamp(-32768.0, 32767.0) as i16;
        s.copy_from_slice(&x.to_le_bytes());
    }
    std::fs::create_dir_all(to.parent()?).ok()?;
    std::fs::write(to, b).ok()
}

#[cfg(windows)]
fn play_file(path: &Path) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_FILENAME, SND_NODEFAULT};
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    unsafe {
        PlaySoundW(wide.as_ptr(), std::ptr::null_mut(), SND_FILENAME | SND_ASYNC | SND_NODEFAULT);
    }
}

#[cfg(not(windows))]
fn play_file(_path: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scaled_copy_of_the_python_tutor() {
        let d = tempfile::tempdir().unwrap();
        let mut wav = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
        wav.extend_from_slice(&[16, 0, 0, 0, 1, 0, 1, 0, 0x80, 0x3e, 0, 0, 0, 0x7d, 0, 0, 2, 0, 16, 0]);
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&4u32.to_le_bytes());
        wav.extend_from_slice(&1000i16.to_le_bytes());
        wav.extend_from_slice(&(-1000i16).to_le_bytes());
        std::fs::write(d.path().join("beep.wav"), &wav).unwrap();
        std::fs::write(d.path().join("config.json"), r#"{"sounds": {"sent": "beep"}, "sound_volume": 0.1}"#).unwrap();
        let s = Sounds { dir: d.path().into(), config: d.path().join("config.json") };
        let f = s.file("sent").unwrap();
        assert!(f.ends_with("cache/beep_10.wav"), "{f:?}");
        let b = std::fs::read(f).unwrap();
        assert_eq!(&b[b.len() - 4..], &[100i16.to_le_bytes(), (-100i16).to_le_bytes()].concat()[..]);
        assert!(s.file("nothing").is_none());
    }
}
