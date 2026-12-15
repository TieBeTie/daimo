//! Bounded, overlapping recognition windows. Final windows stay identical as speech grows.
use audio::spans::Span;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Chunk {
    pub start: usize,
    pub end: usize,
    pub overlap: bool,
}

pub(super) fn bounded(spans: &[Span]) -> Vec<Chunk> {
    const MAX: usize = 12 * 16_000;
    const OVERLAP: usize = 19_200; // 1.2 s of the same speech on either side of a forced cut
    let mut out = Vec::new();
    for span in spans {
        let (mut start, mut overlap) = (span.start, false);
        while span.end.saturating_sub(start) > MAX {
            let end = start + MAX;
            out.push(Chunk { start, end, overlap });
            start = end - OVERLAP;
            overlap = true;
        }
        if span.end > start { out.push(Chunk { start, end: span.end, overlap }); }
    }
    out
}

pub(super) fn stitch(parts: &[(String, bool)]) -> String {
    let normalize = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let mut words: Vec<&str> = Vec::new();
    for (text, overlap) in parts {
        let next: Vec<&str> = text.split_whitespace().collect();
        let mut best = (0, words.len(), 0);
        if *overlap {
            for left in words.len().saturating_sub(12)..words.len() {
                for right in 0..next.len().min(4) {
                    let shared = words[left..].iter().zip(&next[right..]).take_while(|(a, b)| {
                        let a = normalize(a);
                        !a.is_empty() && a == normalize(b)
                    }).count();
                    let tail = words.len() - left - shared;
                    // An exact suffix needs no guess. A longer shared phrase can correct a
                    // truncated boundary word, using the following window's fuller context.
                    let anchored = right == 0 && tail == 0 && shared > 0 || shared >= 3 && tail <= 3;
                    if anchored && shared > best.0 { best = (shared, left, right); }
                }
            }
        }
        if best.0 > 0 { words.truncate(best.1); }
        words.extend_from_slice(&next[best.2..]);
    }
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continuous_speech_is_bounded_covered_and_reuses_the_finished_prefix() {
        let short = bounded(&[Span { start: 0, end: 35 * 16_000 }]);
        let long = bounded(&[Span { start: 0, end: 52 * 16_000 }]);
        assert!(long.len() > 1);
        assert_eq!(short[..short.len() - 1], long[..short.len() - 1]);
        assert_eq!(long.first().unwrap().start, 0);
        assert_eq!(long.last().unwrap().end, 52 * 16_000);
        assert!(!long[0].overlap);
        for pair in long.windows(2) {
            assert!(pair[1].start < pair[0].end, "a word at a cut has context on both sides");
            assert!(pair[1].overlap);
        }
        assert!(long.iter().all(|c| c.end - c.start <= 12 * 16_000));
    }

    #[test]
    fn separate_speech_spans_are_not_treated_as_overlapping() {
        let parts = bounded(&[Span { start: 100, end: 8000 }, Span { start: 40_000, end: 48_000 }]);
        assert_eq!(parts, vec![Chunk { start: 100, end: 8000, overlap: false },
            Chunk { start: 40_000, end: 48_000, overlap: false }]);
    }

    #[test]
    fn stitching_removes_only_shared_boundary_words_and_keeps_repetition() {
        assert_eq!(stitch(&[("Я повторю: очень, очень долго.".into(), false),
            ("очень долго работает распознавание".into(), true)]),
            "Я повторю: очень, очень долго работает распознавание");
        assert_eq!(stitch(&[("Да".into(), false), ("да".into(), false)]), "Да да");
        assert_eq!(stitch(&[("Первый кусок".into(), false), ("другие слова".into(), true)]),
            "Первый кусок другие слова");
    }

    #[test]
    fn a_shared_phrase_replaces_a_badly_decoded_boundary_word() {
        assert_eq!(stitch(&[("Нельзя ли сделать автоматически, типа чтобы он просто подмерть".into(), false),
            ("Типа, чтобы он просто подгонялся по размеру строки".into(), true)]),
            "Нельзя ли сделать автоматически, Типа, чтобы он просто подгонялся по размеру строки");
    }
}
