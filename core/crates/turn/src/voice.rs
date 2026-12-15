use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;

static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\w+").unwrap());
const SAMPLE_RATE: usize = 16_000;

/// How loud the loudest part of a phrase is: the second-loudest piece of `piece_s` seconds (config.json
/// voice_piece_s), as RMS. A click or a knock is one loud piece and does not count; even a one-syllable word gives two.
pub fn voice_level(audio: &[f32], piece_s: f64) -> f64 {
    let piece = ((SAMPLE_RATE as f64 * piece_s) as usize).max(1);
    let mut pieces: Vec<f64> = audio
        .chunks_exact(piece)
        .map(|f| (f.iter().map(|&x| f64::from(x) * f64::from(x)).sum::<f64>() / f.len() as f64).sqrt())
        .collect();
    if pieces.len() < 2 {
        return 0.0;
    }
    pieces.sort_by(f64::total_cmp);
    pieces[pieces.len() - 2]
}

/// config.json voice_rel_level, voice_level_window, voice_min_phrases, voice_levels_kept.
#[derive(Debug, Clone, Copy)]
pub struct FloorCfg {
    /// a phrase of mine is at least this share of the median of my last phrases
    pub rel: f64,
    /// that many last phrases
    pub window: usize,
    /// until this many phrases are known, everything passes
    pub min_phrases: usize,
    /// the levels kept between runs
    pub kept: usize,
}

/// A phrase is mine when it is not much quieter than my last phrases: a share of their median. No loudness in
/// absolute units, so the volume of the microphone does not matter.
#[derive(Debug)]
pub struct VoiceFloor {
    cfg: FloorCfg,
    levels: Vec<f64>,
}

impl VoiceFloor {
    /// levels: those kept from earlier runs.
    pub fn new(cfg: FloorCfg, levels: Vec<f64>) -> Self {
        Self { cfg, levels }
    }

    pub fn floor(&self) -> f64 {
        let mut last: Vec<f64> = self.levels.iter().rev().take(self.cfg.window).copied().collect();
        if last.len() < self.cfg.min_phrases {
            return 0.0;
        }
        last.sort_by(f64::total_cmp);
        let n = last.len();
        let median = if n % 2 == 1 { last[n / 2] } else { (last[n / 2 - 1] + last[n / 2]) / 2.0 };
        self.cfg.rel * median
    }

    pub fn remember(&mut self, level: f64) {
        self.levels.push((level * 1e4).round() / 1e4); // four digits are kept in the file of levels
        let extra = self.levels.len().saturating_sub(self.cfg.kept);
        self.levels.drain(..extra);
    }

    pub fn levels(&self) -> &[f64] {
        &self.levels
    }
}

/// config.json echo_min_words, echo_share.
#[derive(Debug, Clone, Copy)]
pub struct EchoMatch {
    /// a phrase shorter than this many words is never judged an echo
    pub min_words: usize,
    /// this share of its pairs of words found in what the tutor said makes it an echo
    pub share: f64,
}

/// The microphone also hears the speakers: a phrase made of words the tutor has just said is not mine. Pairs of
/// neighbouring words, not single words: "why goodbye" shares words with "goodbye" but not its order. recent: what
/// the tutor said lately (config.json echo_recent_s).
pub fn is_echo(heard: &str, recent: &[&str], m: &EchoMatch) -> bool {
    let lower = heard.to_lowercase();
    let words: Vec<&str> = WORD.find_iter(&lower).map(|m| m.as_str()).collect();
    if words.len() < m.min_words.max(2) {
        return false;
    }
    let said_text = recent.join(" ").to_lowercase();
    let said: Vec<&str> = WORD.find_iter(&said_text).map(|m| m.as_str()).collect();
    let said_pairs: HashSet<(&str, &str)> = said.windows(2).map(|w| (w[0], w[1])).collect();
    let pairs: Vec<(&str, &str)> = words.windows(2).map(|w| (w[0], w[1])).collect();
    pairs.iter().filter(|p| said_pairs.contains(p)).count() as f64 / pairs.len() as f64 >= m.share
}
