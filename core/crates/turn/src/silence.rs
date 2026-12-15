use std::collections::VecDeque;

/// The value with only `share` of `values` above it, by nearest rank: whatever the shape of the values, about that
/// share lies above (the CFAR detectors of radar). Fewer than 1 / share values cannot tell so thin a tail, and their
/// quantile is the largest of them. None for no values.
pub(crate) fn upper_quantile(values: impl IntoIterator<Item = f64>, share: f64) -> Option<f64> {
    let mut sorted: Vec<f64> = values.into_iter().collect();
    if sorted.is_empty() {
        return None;
    }
    sorted.sort_by(f64::total_cmp);
    let rank = ((1.0 - share) * sorted.len() as f64).ceil() as usize;
    Some(sorted[rank.clamp(1, sorted.len()) - 1])
}

/// The silence of this microphone: the loudness of the ticks heard while nobody speaks, the tutor neither, over the
/// last `window` of them. Its floor is the level only `false_alarm` of silent ticks rise above, so a voice is told
/// from the room it is in, not from a level chosen on another microphone.
#[derive(Debug)]
pub struct Silence {
    false_alarm: f64,
    window: usize,
    levels: VecDeque<f64>,
}

impl Silence {
    pub fn new(false_alarm: f64, window: usize) -> Self {
        Self { false_alarm, window: window.max(1), levels: VecDeque::new() }
    }

    /// A tick of silence: the caller knows nobody spoke in it.
    pub fn heard(&mut self, rms: f64) {
        if self.levels.len() == self.window {
            self.levels.pop_front();
        }
        self.levels.push_back(rms);
    }

    /// The level of silence, once any silence was heard.
    pub fn floor(&self) -> Option<f64> {
        upper_quantile(self.levels.iter().copied(), self.false_alarm)
    }
}
