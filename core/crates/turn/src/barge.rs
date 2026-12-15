/// The echo bar: the quantile of the echo at `false_alarm` ("quantile"), or its mean plus `sigma` spreads
/// ("mean_sigma", the bar before 2026-11-22).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Bar {
    Quantile,
    MeanSigma { sigma: f64 },
}

/// config.json: barge_ratio, barge_min_rms, barge_false_alarm, barge_speaker_min, barge_tick_ms and the barge_* times
/// below.
/// Times are seconds: the number of ticks follows from the tick, so a shorter tick changes no time.
#[derive(Debug, Clone, Copy)]
pub struct BargeCfg {
    /// my voice over the speakers must be this many times louder than the loudest echo
    pub ratio: f64,
    /// and never quieter than the silence of the room: this level until the silence is measured
    pub min_rms: f64,
    /// the echo bar is the quantile of the echo heard with only this share of echo ticks above it: the share of ticks
    /// of echo alone that would pass for a voice (config.json barge_false_alarm)
    pub false_alarm: f64,
    /// how the echo bar is made (config.json barge_bar): two ways are kept so that the metrics can compare them
    pub bar: Bar,
    /// and the print of its last 0.8 s at least this like mine (asr::speaker): a loud film is not me
    pub voice_min: f32,
    /// how often `tick` is called, ms (config.json barge_tick_ms)
    pub tick_ms: u64,
    /// loud ticks in a row that make a cut-in over the echo: one alone is a knock (barge_over_ticks)
    pub over_ticks: u32,
    /// a held voice: this many times the echo bar (barge_held_ratio) ...
    pub held_ratio: f64,
    /// ... for this long, s (barge_held_s): once a reply is made its sentences play back to back, with no gap
    pub held_s: f64,
    /// and the bar is made of the last this many seconds of echo (barge_echo_s)
    pub echo_s: f64,
    /// after a sentence the room rings this long, s, and no voice is taken in it (barge_ring_s)
    pub ring_s: f64,
    /// between sentences a voice must reach this share of the echo bar (barge_gap_ratio)
    pub gap_ratio: f64,
}

impl BargeCfg {
    /// How many ticks last `s` seconds, at least one.
    pub fn ticks(&self, s: f64) -> u32 {
        ((s * 1000.0 / self.tick_ms.max(1) as f64).round() as u32).max(1)
    }
}

/// Tells my voice from the tutor's own echo while it speaks, by loudness: the microphone hears what the echo
/// canceller leaves of the speakers, so my voice must be clearly louder than the loudest echo of the last seconds.
#[derive(Debug)]
pub struct Barge {
    cfg: BargeCfg,
    barged: bool,
    hits: u32,
    echo_hist: Vec<f64>,
    /// the loudest echo so far, kept between sentences and replies: the speakers do not change
    echo_ref: f64,
    quiet: u32, // ticks since the tutor was last audible
    long: u32,  // ticks in a row of a voice a little louder than the echo
    /// the silence of the room this microphone hears ([`crate::Silence`]); config.json barge_min_rms until it is measured
    floor: f64,
}

impl Barge {
    pub fn new(cfg: BargeCfg) -> Self {
        Self { cfg, barged: false, hits: 0, echo_hist: Vec::new(), echo_ref: 0.0, quiet: 0, long: 0, floor: cfg.min_rms }
    }

    /// Whether I have cut in over this reply already: from then on my voice is my phrase, not to be checked.
    /// The silence of the room as measured now: a voice must rise over it.
    pub fn set_floor(&mut self, floor: f64) {
        self.floor = floor;
    }

    pub fn echo_level(&self) -> f64 { self.echo_ref }

    pub fn floor_level(&self) -> f64 { self.floor }

    pub fn cut(&self) -> bool {
        self.barged
    }

    /// The voice check of a candidate that [`Barge::tick`] returned: `like` is the similarity of the probe's print to
    /// mine, None when there is no verdict (the check is off, the probe is too short). Not mine: the candidate is
    /// dropped and the loudness count starts again, so the net is asked at most every other tick.
    pub fn confirm(&mut self, like: Option<f32>) -> bool {
        if like.is_none_or(|l| l >= self.cfg.voice_min) {
            return true;
        }
        self.drop_candidate();
        false
    }

    /// The candidate is not a cut-in (another voice, too quiet to be mine): the loudness count starts again.
    pub fn drop_candidate(&mut self) {
        self.barged = false;
        self.hits = 0;
        self.long = 0;
    }

    /// The tutor has nothing more to say.
    pub fn silent(&mut self) {
        self.barged = false;
        self.hits = 0;
        self.echo_hist.clear();
        self.quiet = 0;
        self.long = 0;
    }

    /// One tick while the tutor speaks. audible: a sentence is playing (between sentences the next one is still
    /// being made); rms: the loudness of this tick; voiced: the detector hears voice at the end of the last 0.8 s;
    /// talking: I was already talking when it began. Returns how I cut in, once per reply: "early", "over" (louder
    /// than the echo) or "gap" (a voice between two sentences).
    pub fn tick(&mut self, audible: bool, rms: f64, voiced: bool, talking: bool) -> Option<&'static str> {
        if self.barged {
            return None;
        }
        let c = self.cfg;
        if talking {
            self.barged = true;
            return Some("early");
        }
        self.quiet = if audible { 0 } else { self.quiet + 1 };
        if !self.echo_hist.is_empty() {
            match c.bar {
                // the (1 - false_alarm) quantile of the echo, by nearest rank: whatever the shape of the echo, about
                // that share of its ticks lies above the bar (CFAR of radar). A window shorter than 1 / false_alarm
                // ticks cannot tell so thin a tail, and its bar is its loudest tick.
                Bar::Quantile => {
                    if let Some(q) = crate::silence::upper_quantile(self.echo_hist.iter().copied(), c.false_alarm) {
                        self.echo_ref = q;
                    }
                }
                // the bar of before: the mean plus `sigma` spreads, as if the echo were normal
                Bar::MeanSigma { sigma } => {
                    let n = self.echo_hist.len() as f64;
                    let mean = self.echo_hist.iter().sum::<f64>() / n;
                    let spread = (self.echo_hist.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n).sqrt();
                    self.echo_ref = mean + sigma * spread;
                }
            }
        }
        let reference = self.echo_ref;
        let (how, thr) = if audible {
            // the very first reply has no echo to compare with yet
            ("over", (!self.echo_hist.is_empty() || reference > 0.0).then(|| (c.ratio * reference).max(self.floor)))
        } else {
            // nothing audible: any voice now is mine; the room may ring for a moment after a sentence
            ("gap", (self.quiet > c.ticks(c.ring_s)).then(|| (c.gap_ratio * reference).max(self.floor)))
        };
        // once the reply is fully made its sentences play back to back with no gap, so a voice only a little
        // louder than the echo, but held for most of a second, is mine too (2026-11-13: I could not cut in then)
        let held = audible && reference > 0.0 && voiced && rms > (c.held_ratio * reference).max(self.floor);
        self.long = if held { self.long + 1 } else { 0 };
        if self.long >= c.ticks(c.held_s) {
            self.barged = true;
            return Some("held");
        }
        self.hits = if voiced && thr.is_some_and(|threshold| rms > threshold) { self.hits + 1 } else { 0 };
        if audible && self.hits == 0 && self.long == 0 {
            self.echo_hist.push(rms); // only echo teaches the reference, never a tick that may be my voice
            if self.echo_hist.len() > c.ticks(c.echo_s) as usize {
                self.echo_hist.remove(0);
            }
        }
        if self.hits >= c.over_ticks {
            self.barged = true;
            return Some(how);
        }
        None
    }
}
