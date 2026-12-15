use std::sync::LazyLock;

use regex::Regex;

static CALLOUT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[![a-z]+\]").unwrap());
static SNAKE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\w)_(\w)").unwrap());
static EMOJI: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("[\u{1F000}-\u{1FAFF}\u{2600}-\u{27BF}\u{FE0F}\u{200D}]").unwrap());
static MARKUP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[*`#>$\\|~^]").unwrap());
static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());
static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\w").unwrap());

/// What of a piece is said aloud, as voice_loop.clean_for_speech: no markdown signs, no emoji, `norm_eval` as two
/// words; a piece with no word in it (a lone «…», the model's way to stay silent) is nothing.
pub fn clean_for_speech(text: &str) -> String {
    let t = CALLOUT.replace_all(text, " ");
    // twice: "a_b_c" overlaps, and the regex crate has no look-around
    let t = SNAKE.replace_all(&t, "$1 $2");
    let t = SNAKE.replace_all(&t, "$1 $2");
    let t = EMOJI.replace_all(&t, "");
    let t = MARKUP.replace_all(&t, " ");
    let t = SPACES.replace_all(&t, " ").trim().to_string();
    if WORD.is_match(&t) {
        t
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::clean_for_speech;

    #[test]
    fn what_is_not_said() {
        assert_eq!(clean_for_speech("…"), "");
        assert_eq!(clean_for_speech("  \n "), "");
        assert_eq!(clean_for_speech("**Да**, `norm_eval_mode` 👍"), "Да , norm eval mode");
        assert_eq!(clean_for_speech("> [!question] Почему?"), "Почему?");
    }
}
