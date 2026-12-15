//! «Записать мой голос» (Settings, «Микрофон»): the calibration «Только мой голос» needs. Daimo shows and reads out
//! the phrases of the locale (`voice_print.phrase.N`, config.json `voice_print.phrases` of them), the person repeats
//! each, and the audio of each repeat is a take in the state folder (`voice-takes/take-N.wav`, 16 kHz, 16 bit). The
//! print of CAM++ is made from these takes (listen::my_print) and kept in the cache beside them. The switch «Только мой
//! голос» stays off and greyed until a print exists.
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The folder of the takes inside the state folder, and the pattern of listen::takes_files for them.
pub const TAKES: &str = "voice-takes";
pub const TAKES_PATTERN: &str = "voice-takes/*.wav";

pub fn takes_dir(state: &Path) -> PathBuf {
    state.join(TAKES)
}

fn takes(state: &Path) -> Vec<PathBuf> {
    crate::listen::takes_files(state, TAKES_PATTERN)
}

/// Whether a print of my voice exists: all the takes of a calibration, or a print kept in the cache (made from the
/// recordings of config.json speaker_takes).
pub fn exists(state: &Path, cache: &Path, phrases: usize) -> bool {
    takes(state).len() >= phrases.max(1)
        || std::fs::read_to_string(cache).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()).is_some_and(|v| v["print"].is_array())
}

/// «Удалить отпечаток»: the takes and the kept print go.
pub fn forget(state: &Path, cache: &Path) {
    for take in takes(state) {
        let _ = std::fs::remove_file(take);
    }
    let _ = std::fs::remove_file(cache);
}

/// The audio as a .wav of 16 kHz, 16 bit, one channel, with the 44 bytes of header listen::my_print skips.
pub fn write_wav(path: &Path, samples: &[f32]) -> std::io::Result<()> {
    let data = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&16_000u32.to_le_bytes());
    out.extend_from_slice(&32_000u32.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, out)
}

/// The phrase the listener hears next while a calibration waits for it: its audio goes to the take it names, once.
pub fn save_capture(capture: &Mutex<Option<PathBuf>>, phrase: &[f32]) -> Option<PathBuf> {
    let path = capture.lock().unwrap().take()?;
    write_wav(&path, phrase).ok().map(|_| path)
}

/// The folder the takes of a recording under way go to: they replace the takes of `TAKES` only once the last phrase
/// is repeated, so a recording stopped half way leaves the print made before as it was.
pub const NEW_TAKES: &str = "voice-takes-new";

/// A calibration under way: how many phrases there are and which one is next. The words of a phrase are taken from
/// the locale each time it is shown, so they follow the language of the interface.
#[derive(Debug, Clone, PartialEq)]
pub struct Calibration {
    phrases: usize,
    at: usize,
    state: PathBuf,
}

/// What follows a repeat: another phrase to show and read out, or the end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    More,
    Done,
}

impl Calibration {
    /// A new calibration in the state folder, of `phrases` phrases of the locale; a recording left half way goes.
    pub fn start(state: &Path, phrases: usize) -> Self {
        let _ = std::fs::remove_dir_all(state.join(NEW_TAKES));
        Self { phrases: phrases.max(1), at: 0, state: state.to_path_buf() }
    }

    /// The phrase to repeat now, in the words of `locale`.
    pub fn phrase(&self, locale: &str) -> Option<String> {
        (self.at < self.phrases).then(|| crate::locale::strings(locale).t(&format!("voice_print.phrase.{}", self.at + 1)))
    }

    /// The card of the phrase now in the words of `locale`: «Повторите (1 из 4): …».
    pub fn card(&self, locale: &str) -> String {
        let (n, of) = self.progress();
        crate::locale::strings(locale).f("voice_print.repeat", &[&n.to_string(), &of.to_string(), &self.phrase(locale).unwrap_or_default()])
    }

    /// The take the repeat of the phrase now goes to.
    pub fn take(&self) -> PathBuf {
        self.state.join(NEW_TAKES).join(format!("take-{}.wav", self.at + 1))
    }

    /// The phrase was repeated (its take is written): the next one, or the end, when the new takes take the place of
    /// the old ones.
    pub fn repeated(&mut self) -> Next {
        self.at += 1;
        if self.at < self.phrases {
            return Next::More;
        }
        for take in takes(&self.state) {
            let _ = std::fs::remove_file(take);
        }
        let (new, dir) = (self.state.join(NEW_TAKES), takes_dir(&self.state));
        let _ = std::fs::create_dir_all(&dir);
        for e in std::fs::read_dir(&new).into_iter().flatten().flatten() {
            let _ = std::fs::rename(e.path(), dir.join(e.file_name()));
        }
        let _ = std::fs::remove_dir_all(&new);
        Next::Done
    }

    /// «Стоп» or Esc: the takes of this recording go, the print made before stays.
    pub fn stop(&self) {
        let _ = std::fs::remove_dir_all(self.state.join(NEW_TAKES));
    }

    /// How far it is: the number of the phrase now and how many there are.
    pub fn progress(&self) -> (usize, usize) {
        (self.at + 1, self.phrases)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(seconds: f32) -> Vec<f32> {
        (0..(seconds * 16_000.0) as usize).map(|i| 0.3 * (i as f32 * 0.07).sin()).collect()
    }

    /// The phrases of the locale are repeated one by one; each repeat is a take; after the last the print exists.
    #[test]
    fn a_calibration_records_each_phrase_and_then_the_print_exists() {
        let d = tempfile::tempdir().unwrap();
        let cache = d.path().join("voice-print.json");
        assert!(!exists(d.path(), &cache, 3), "no takes, no print");
        let mut c = Calibration::start(d.path(), 3);
        let first = c.phrase("ru").unwrap();
        assert_eq!(first, crate::locale::strings("ru").t("voice_print.phrase.1"));
        assert_ne!(first, "voice_print.phrase.1", "the phrase is in the locale");
        let capture = Mutex::new(None);
        for n in 1..=3 {
            *capture.lock().unwrap() = Some(c.take());
            let saved = save_capture(&capture, &tone(1.0)).unwrap();
            assert!(saved.ends_with(format!("take-{n}.wav")));
            assert!(capture.lock().unwrap().is_none(), "one phrase, one take");
            assert!(!exists(d.path(), &cache, 3) || n == 3, "the takes count only once the last phrase is done");
            let next = c.repeated();
            assert_eq!(next == Next::Done, n == 3);
        }
        assert!(exists(d.path(), &cache, 3));
        let wav = std::fs::read(takes_dir(d.path()).join("take-1.wav")).unwrap();
        assert_eq!((&wav[..4], &wav[8..12], u32::from_le_bytes(wav[24..28].try_into().unwrap())), (&b"RIFF"[..], &b"WAVE"[..], 16_000));
        assert_eq!(wav.len(), 44 + 2 * 16_000, "the header listen::my_print skips, then 16 bit samples");
        assert_eq!(save_capture(&capture, &tone(0.1)), None, "nothing captured when nothing waits");
    }

    /// «Удалить отпечаток» takes the takes and the kept print away; a print kept from the recordings counts too.
    #[test]
    fn forget_removes_the_takes_and_the_kept_print() {
        let d = tempfile::tempdir().unwrap();
        let cache = d.path().join("voice-print.json");
        std::fs::write(&cache, r#"{"takes":"recordings/*/*.wav","print":[0.5,0.5]}"#).unwrap();
        assert!(exists(d.path(), &cache, 3), "the author's print from his recordings");
        write_wav(&takes_dir(d.path()).join("take-1.wav"), &tone(0.5)).unwrap();
        forget(d.path(), &cache);
        assert!(!exists(d.path(), &cache, 1) && !cache.exists());
        let again = Calibration::start(d.path(), 2);
        assert_eq!(again.progress(), (1, 2));
    }

    /// The phrases follow the language of the interface when they are shown, not the one of the start: the card
    /// and the phrase read out in Russian when the interface is Russian (the tester saw English ones, 2026-11-29).
    #[test]
    fn the_phrases_follow_the_language_of_the_interface() {
        let d = tempfile::tempdir().unwrap();
        let c = Calibration::start(d.path(), 4);
        let (ru, en) = (crate::locale::strings("ru"), crate::locale::strings("en"));
        assert_eq!(c.card("ru"), ru.f("voice_print.repeat", &["1", "4", &ru.t("voice_print.phrase.1")]));
        assert!(c.card("ru").starts_with("Повторите (1 из 4)"), "{}", c.card("ru"));
        assert_eq!(c.card("en"), en.f("voice_print.repeat", &["1", "4", &en.t("voice_print.phrase.1")]));
        assert_ne!(c.phrase("ru"), c.phrase("en"));
    }

    /// «Стоп» or Esc stops a recording at any phrase: its takes go, the print made before stays as it was, and
    /// nothing waits for a phrase any more.
    #[test]
    fn a_stopped_recording_keeps_the_print_made_before() {
        let d = tempfile::tempdir().unwrap();
        let cache = d.path().join("voice-print.json");
        for n in 1..=2 {
            write_wav(&takes_dir(d.path()).join(format!("take-{n}.wav")), &tone(0.5)).unwrap();
        }
        assert!(exists(d.path(), &cache, 2), "a print made before");
        let mut c = Calibration::start(d.path(), 2);
        let capture = Mutex::new(Some(c.take()));
        save_capture(&capture, &tone(0.5)).unwrap();
        assert_eq!(c.repeated(), Next::More);
        c.stop();
        assert!(exists(d.path(), &cache, 2), "the print before stays");
        assert_eq!(takes(d.path()).len(), 2);
        assert!(!d.path().join(NEW_TAKES).exists(), "the takes of the stopped recording are gone");
    }
}
