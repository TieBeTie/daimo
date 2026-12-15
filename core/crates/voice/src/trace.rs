//! A trace of the sound of one sentence, for the log: where it went silent inside the sentence, and why.
//!
//! Two kinds of hole are told apart. A gap: the queue of the speakers ran dry before the next piece of the sentence
//! came, so the synthesis, the stretch or the thread that feeds the queue was late. A late callback: the sound card
//! asked for its next buffer much later than one buffer's length, so the whole program was held up (the processor
//! busy elsewhere) and the card played silence or repeated itself. Both sound as a short «тук» in the words.

/// Holes in a sentence's sound: times in seconds from any fixed origin.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Gaps {
    dry_at: Option<f64>, // when the queue runs out if nothing more comes
    pub count: u32,
    pub total_s: f64,
    pub longest_s: f64,
}

impl Gaps {
    /// A piece of the sentence went into the queue at `now`, which then holds `queued_after` seconds.
    pub fn pushed(&mut self, now: f64, queued_after: f64) {
        if let Some(dry) = self.dry_at {
            if now > dry {
                let gap = now - dry;
                self.count += 1;
                self.total_s += gap;
                self.longest_s = self.longest_s.max(gap);
            }
        }
        self.dry_at = Some(now + queued_after);
    }
}

/// How much later than expected the card asked for its next buffer: `interval_s` since the call before, for a buffer
/// of `frames` at `rate`. None when it came in time, that is within twice the buffer's length (the card's own timing
/// wobbles by a fraction of a buffer).
pub fn late_by(interval_s: f64, frames: usize, rate: u32) -> Option<f64> {
    let buffer = frames as f64 / f64::from(rate.max(1));
    (interval_s > 2.0 * buffer).then(|| interval_s - buffer)
}

/// Late callbacks of the card while it had something to play.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Late {
    pub count: u32,
    pub longest_s: f64,
}

impl Late {
    pub fn add(&mut self, over_s: f64) {
        self.count += 1;
        self.longest_s = self.longest_s.max(over_s);
    }
}

/// The line of the log for one sentence: nothing when it sounded whole.
pub fn line(gaps: &Gaps, late: &Late, speed: f64, seconds: f64) -> Option<String> {
    if gaps.count == 0 && late.count == 0 {
        return None;
    }
    Some(format!(
        "holes in {seconds:.2}s of speech at speed {speed:.2}: {} gap(s) of the queue, {:.0} ms in all, longest {:.0} ms; {} late call(s) of the card, longest {:.0} ms over",
        gaps.count,
        gaps.total_s * 1000.0,
        gaps.longest_s * 1000.0,
        late.count,
        late.longest_s * 1000.0
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The demo of 2026-12-05 (20:33): «как будто выключается звук… тук-тук-тук» while the agent spoke and acted, and
    /// the log had no trace of it. A piece that comes after the queue ran dry is a gap of the length it waited.
    #[test]
    fn a_piece_that_comes_after_the_queue_ran_dry_is_a_gap() {
        let mut g = Gaps::default();
        g.pushed(0.0, 0.5); // dry at 0.5
        g.pushed(0.3, 0.6); // in time: dry at 0.9
        assert_eq!(g.count, 0);
        g.pushed(0.98, 0.4); // 80 ms of silence
        g.pushed(1.40, 0.2); // 20 ms more
        assert_eq!(g.count, 2);
        assert!((g.total_s - 0.10).abs() < 1e-9 && (g.longest_s - 0.08).abs() < 1e-9, "{g:?}");
    }

    #[test]
    fn a_card_that_asks_more_than_two_buffers_late_is_late() {
        // 480 frames at 48 kHz: one buffer is 10 ms
        assert_eq!(late_by(0.012, 480, 48_000), None, "the card's own wobble");
        let over = late_by(0.045, 480, 48_000).unwrap();
        assert!((over - 0.035).abs() < 1e-9, "{over}");
    }

    #[test]
    fn a_whole_sentence_writes_nothing() {
        assert_eq!(line(&Gaps::default(), &Late::default(), 1.2, 3.0), None);
        let mut late = Late::default();
        late.add(0.035);
        let l = line(&Gaps::default(), &late, 1.2, 3.0).unwrap();
        assert!(l.contains("1 late call") && l.contains("35 ms over") && l.contains("speed 1.20"), "{l}");
    }
}
