//! The tutor's icon, as voice/tray.py draws it: the ring is the microphone and me, the core is the tutor.
//!
//! Ring: grey off, amber closed (F6), moon-white open, brighter white while I speak and as thick as I am loud,
//! warm pink while it is surely my voice (by its print), dashed while it waits whether I go on, yellow for a moment when I cut in; while recognition loads it spins like a
//! centrifuge. Core: two flags apart, green while the voice detector lets my voice through and it is recorded, dark green
//! while the audio is with recognition (green wins when both are on; recognition coming on then is a short dark-green
//! blink), blue while the message is sent and the model works on it (and breathes), purple while it speaks. The
//! colours and the blink come from config.json `tray_centre` ([`set_centre`]).
//! An arc runs round the core while a command is carried out; a red wave spreads from the centre when one fails.
//!
//! [`Animator`] is pure: state and time in, a frame key out, so the motion is tested without a screen. [`draw`]
//! turns a key into 32×32 RGBA.

use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};

pub const SIZE: u32 = 32;
const OUTER: f32 = 30.0; // on a 64×64 canvas
const SPIN_MAX: f32 = 900.0;
const SPIN_UP: f32 = 0.35;
const FRICTION: f32 = 1100.0;
const BLADES: f32 = 3.0;
const GAP: f32 = 40.0;
const BREATH_S: f32 = 2.4; // one breath of the core while the model thinks
const BREATH_DEPTH: f32 = 0.15;
const ORBIT_R: f32 = 19.0;
const ORBIT_DEG_S: f32 = 300.0;
const WAVE_FROM: f32 = 8.0;
/// the ring when the microphone is closed, and when I cut in: the same colour, the same meaning "not listening"
// the star of a compaction: needles that are damped oscillators on a ring, each pulled by its two neighbours
const STAR_N: usize = 12;
const STAR_OMEGA: f32 = 10.0; // rad/s
const STAR_ZETA: f32 = 0.45; // under-damped: soft swing, no sharp jerk
const STAR_COUPLING: f32 = 45.0;
const STAR_PERIOD: f32 = 1.6; // seconds for the push to go once round the star
const STAR_PUSH: f32 = 130.0;
const STAR_STEP: f32 = 1.0 / 240.0;
const STAR_COLOUR: &str = "#fde68a";
const AMBER: &str = "#f59e0b";
pub const MAX_FPS: f32 = 60.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ring {
    Off,
    Loading,
    Paused,
    Listening,
    You,
    /// my own voice, by its print (only my voice is on): what is said now will be sent
    Me,
    Held,
    Barge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Core {
    Transcribing,
    Thinking,
    Speaking,
}

fn ring_colour(r: Ring) -> &'static str {
    match r {
        Ring::Off => "#6b7280",
        Ring::Loading => "#94a3b8",
        Ring::Paused => AMBER,
        Ring::Listening => "#e2e8ee",
        Ring::You => "#ffffff",
        Ring::Me => "#fbb4c4", // warm pink
        Ring::Held => "#cbd5e1",
        Ring::Barge => "#e2e8ee", // the amber comes over it, see Animator::barge
    }
}

/// The colours of the centre and how long recognition blinks when it comes on while the voice is recorded
/// (config.json `tray_centre`).
#[derive(Debug, Clone, PartialEq)]
pub struct Centre {
    pub recording: String,
    pub recognising: String,
    pub thinking: String,
    pub speaking: String,
    pub blink_s: f32,
}

impl Default for Centre {
    /// Before the config is read: the colours of voice/config.json `tray_centre`.
    fn default() -> Self {
        Self { recording: "#22c55e".into(), recognising: "#15803d".into(), thinking: "#3b82f6".into(), speaking: "#a855f7".into(), blink_s: 0.15 }
    }
}

static CENTRE: std::sync::OnceLock<Centre> = std::sync::OnceLock::new();

/// The centre of the config, once at the start: every icon drawn from then on takes it.
pub fn set_centre(c: Centre) {
    let _ = CENTRE.set(c);
}

/// What the centre shows now, by the two flags of the voice and the state of the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lit {
    Recording,
    Recognising,
    Thinking,
    Speaking,
}

pub fn words(ring: Ring, core: Option<Core>, lang: &str) -> String {
    let s = crate::locale::strings(lang);
    let r = s.t(match ring {
        Ring::Off => "tray.ring.off",
        Ring::Loading => "tray.ring.loading",
        Ring::Paused => "tray.ring.paused",
        Ring::Listening => "tray.ring.listening",
        Ring::You => "tray.ring.you",
        Ring::Me => "tray.ring.me",
        Ring::Held => "tray.ring.held",
        Ring::Barge => "tray.ring.barge",
    });
    let c = match core {
        None => String::new(),
        Some(Core::Transcribing) => format!(", {}", s.t("tray.core.transcribing")),
        Some(Core::Thinking) => format!(", {}", s.t("tray.core.thinking")),
        Some(Core::Speaking) => format!(", {}", s.t("tray.core.speaking")),
    };
    format!("{}{r}{c}", s.t("tray.prefix"))
}

impl Lit {
    fn of(s: &State, blinking: bool) -> Option<Lit> {
        let recog = s.recog || s.core == Some(Core::Transcribing);
        match s.core {
            Some(Core::Speaking) => Some(Lit::Speaking),
            _ if s.vad && blinking => Some(Lit::Recognising),
            _ if s.vad => Some(Lit::Recording),
            _ if recog => Some(Lit::Recognising),
            Some(Core::Thinking) => Some(Lit::Thinking),
            _ => None,
        }
    }

    fn colour(self, c: &Centre) -> String {
        match self {
            Lit::Recording => c.recording.clone(),
            Lit::Recognising => c.recognising.clone(),
            Lit::Thinking => c.thinking.clone(),
            Lit::Speaking => c.speaking.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct State {
    pub ring: Ring,
    pub core: Option<Core>,
    /// how loud I am now (RMS)
    pub level: f32,
    /// a command (open, go to, draw, Live) is being carried out
    pub acting: bool,
    /// a command has just failed
    pub error: bool,
    /// the conversation is being compacted
    pub compacting: bool,
    /// the voice detector lets my voice through: it is recorded
    pub vad: bool,
    /// the audio is with recognition
    pub recog: bool,
}

/// The state in words, for the tooltip and the header of the menu.
pub fn describe(s: &State, lang: &str) -> String {
    let w = crate::locale::strings(lang);
    let mut t = words(s.ring, s.core, lang);
    for (on, key) in [(s.vad, "tray.core.recording"), (s.recog && s.core != Some(Core::Transcribing), "tray.core.transcribing")] {
        if on {
            t.push_str(&format!(", {}", w.t(key)));
        }
    }
    for (on, key) in [(s.acting, "tray.acting"), (s.compacting, "tray.compacting"), (s.error, "tray.error")] {
        if on {
            t.push_str(&format!(", {}", w.t(key)));
        }
    }
    t
}

/// One frame: everything that decides its pixels, rounded so that equal frames compare equal.
#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    pub colour: String,
    pub width_q: i32,                    // ring width, quarters of a canvas pixel
    pub core: Option<(String, i32)>,     // core colour and radius in quarters
    pub dashes: Option<(i32, i32, i32)>, // blades, phase in degrees, gap in degrees
    pub orbit: Option<(i32, i32)>,       // the arc round the core: phase in degrees, width in quarters
    pub wave: Option<(i32, u8)>,         // the red wave of an error: radius in quarters, opacity
    pub star: Option<Vec<i32>>,          // the needle lengths of a compaction, in quarters, one per needle
}

fn ease(v: f32, target: f32, dt: f32, up: f32, down: f32) -> f32 {
    v + (target - v) * (1.0 - (-dt / if target > v { up } else { down }).exp())
}

fn loudness(rms: f32, low: f32, high: f32) -> f32 {
    if rms <= low {
        0.0
    } else {
        ((rms / low).ln() / (high / low).ln()).min(1.0)
    }
}

fn mix(a: &str, b: &str, t: f32) -> String {
    let p = |s: &str, i: usize| u8::from_str_radix(&s[i..i + 2], 16).unwrap() as f32;
    let c: Vec<String> =
        [1, 3, 5].iter().map(|&i| format!("{:02x}", (p(a, i) + (p(b, i) - p(a, i)) * t).round() as u8)).collect();
    format!("#{}", c.concat())
}

#[derive(Debug)]
pub struct Animator {
    width: f32,
    core_r: f32,
    core_colour: Option<String>,
    centre: Centre,
    /// the seconds left of the dark-green blink, and whether recognition was on at the last frame
    blink: f32,
    was_recog: bool,
    spin: f32,
    phase: f32,
    orbit: f32,
    orbit_phase: f32,
    breath_t: f32,
    wave_r: f32,
    wave_a: f32,
    was_error: bool,
    /// how far the ring has turned amber for a cut-in, 0 to 1
    barge: f32,
    star_u: [f32; STAR_N],
    star_v: [f32; STAR_N],
    star_t: f32,
}

impl Default for Animator {
    fn default() -> Self {
        Self {
            width: 6.0,
            core_r: 0.0,
            core_colour: None,
            centre: CENTRE.get().cloned().unwrap_or_default(),
            blink: 0.0,
            was_recog: false,
            spin: 0.0,
            phase: 0.0,
            orbit: 0.0,
            orbit_phase: 0.0,
            breath_t: 0.0,
            wave_r: 0.0,
            wave_a: 0.0,
            was_error: false,
            barge: 0.0,
            star_u: [0.0; STAR_N],
            star_v: [0.0; STAR_N],
            star_t: 0.0,
        }
    }
}

impl Animator {
    /// An animator with its own colours of the centre, not those of the config.
    pub fn with_centre(centre: Centre) -> Self {
        Self { centre, ..Self::default() }
    }

    /// The next frame after dt seconds, and whether anything is still moving (then frames come at MAX_FPS).
    pub fn step(&mut self, s: State, dt: f32) -> (Key, bool) {
        let dt = dt.min(0.2);
        let target_w = match s.ring {
            Ring::Off => 6.0,
            Ring::You | Ring::Me => 8.0 + 8.0 * loudness(s.level, 0.015, 0.25),
            _ => 8.0,
        };
        self.width = ease(self.width, target_w, dt, 0.04, 0.15);
        let recog = s.recog || s.core == Some(Core::Transcribing);
        if recog && !self.was_recog && s.vad {
            self.blink = self.centre.blink_s;
        }
        self.was_recog = recog;
        let lit = Lit::of(&s, self.blink > 0.0);
        self.blink = (self.blink - dt).max(0.0);
        let target_c = if let Some(l) = lit {
            self.core_colour = Some(l.colour(&self.centre));
            14.0
        } else {
            0.0
        };
        let limit = OUTER - self.width - 2.5;
        self.core_r = ease(self.core_r, target_c, dt, 0.05, 0.12).min(limit);
        if s.ring == Ring::Loading {
            self.spin += (SPIN_MAX - self.spin) * (1.0 - (-dt / SPIN_UP).exp());
        } else {
            self.spin = (self.spin - FRICTION * dt).max(0.0);
        }
        self.phase = (self.phase + self.spin * dt) % (360.0 / BLADES);
        // every light follows dx/dt = (target - x) / tau; the orbit and the wave are such x too
        self.orbit = ease(self.orbit, if s.acting { 1.0 } else { 0.0 }, dt, 0.08, 0.2);
        self.orbit_phase = (self.orbit_phase + ORBIT_DEG_S * dt) % 360.0;
        let thinking = lit == Some(Lit::Thinking);
        self.breath_t = if thinking { (self.breath_t + dt) % BREATH_S } else { 0.0 };
        let breath = 1.0 - BREATH_DEPTH * 0.5 * (1.0 - (std::f32::consts::TAU * self.breath_t / BREATH_S).cos());
        if s.error && !self.was_error {
            (self.wave_r, self.wave_a) = (WAVE_FROM, 1.0);
        }
        self.was_error = s.error;
        // the star: u_k'' + 2 zeta omega u_k' + omega^2 u_k = c (u_{k-1} - 2 u_k + u_{k+1}) + f_k(t)
        let mut left = dt;
        while left > 0.0 {
            let h = left.min(STAR_STEP);
            left -= h;
            if s.compacting {
                self.star_t = (self.star_t + h) % STAR_PERIOD;
            }
            let u = self.star_u;
            for k in 0..STAR_N {
                let push = if s.compacting {
                    let turn = self.star_t / STAR_PERIOD - k as f32 / STAR_N as f32;
                    STAR_PUSH * (std::f32::consts::TAU * turn).sin().max(0.0)
                } else {
                    0.0
                };
                let lap = u[(k + STAR_N - 1) % STAR_N] - 2.0 * u[k] + u[(k + 1) % STAR_N];
                let a = -STAR_OMEGA * STAR_OMEGA * u[k] - 2.0 * STAR_ZETA * STAR_OMEGA * self.star_v[k] + STAR_COUPLING * lap + push;
                self.star_v[k] += a * h;
            }
            for k in 0..STAR_N {
                self.star_u[k] += self.star_v[k] * h;
            }
        }
        let star_on = s.compacting || self.star_u.iter().any(|u| u.abs() > 0.04);
        self.barge = ease(self.barge, if s.ring == Ring::Barge { 1.0 } else { 0.0 }, dt, 0.03, 0.3);
        if self.barge > 0.995 {
            self.barge = 1.0; // an exponential never arrives; the colour does
        }
        if self.wave_a > 0.0 {
            self.wave_r = ease(self.wave_r, OUTER, dt, 0.10, 0.10);
            self.wave_a = ease(self.wave_a, 0.0, dt, 0.22, 0.22);
            if self.wave_a < 0.03 {
                self.wave_a = 0.0;
            }
        }
        let (colour, dashes) = if self.spin > 0.0 || s.ring == Ring::Loading {
            let fast = self.spin / SPIN_MAX;
            if s.ring == Ring::Loading {
                (
                    ring_colour(Ring::Loading).to_string(),
                    Some((3, self.phase.round() as i32, (GAP * fast).max(4.0) as i32)),
                )
            } else {
                let c = mix(ring_colour(Ring::Listening), ring_colour(Ring::Loading), fast);
                (c, Some((3, self.phase.round() as i32, (GAP * fast).round() as i32)))
            }
        } else if s.ring == Ring::Held {
            (ring_colour(s.ring).to_string(), Some((12, 0, 10)))
        } else {
            (ring_colour(s.ring).to_string(), None)
        };
        let moving = self.spin > 0.0
            || s.ring == Ring::Loading
            || (self.width - target_w).abs() > 0.05
            || (self.core_r - target_c.min(limit)).abs() > 0.05
            || matches!(s.ring, Ring::You | Ring::Me)
            || s.core == Some(Core::Speaking)
            || self.blink > 0.0
            || thinking
            || self.orbit > 0.02
            || self.wave_a > 0.0
            || self.barge > 0.01
            || star_on;
        let core = (self.core_r > 0.5 && !star_on)
            .then(|| (self.core_colour.clone().unwrap_or_else(|| "#000000".into()), (self.core_r * breath * 4.0).round() as i32));
        let dashes = dashes.filter(|d| d.2 > 0);
        let colour = if self.barge > 0.01 { mix(&colour, AMBER, self.barge) } else { colour };
        let orbit = (self.orbit > 0.02).then(|| (self.orbit_phase.round() as i32, (self.orbit * 12.0).round() as i32));
        let wave = (self.wave_a > 0.0).then(|| ((self.wave_r * 4.0).round() as i32, (self.wave_a * 255.0).round() as u8));
        let star = star_on.then(|| {
            self.star_u.iter().map(|u| ((2.5 + 8.0 * u.clamp(0.0, 1.2)) * 4.0).round() as i32).collect::<Vec<_>>()
        });
        (Key { colour, width_q: (self.width * 4.0).round() as i32, core, dashes, orbit, wave, star }, moving)
    }
}

fn color(hex: &str) -> Color {
    color_a(hex, 255)
}

fn color_a(hex: &str, alpha: u8) -> Color {
    let p = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).unwrap();
    Color::from_rgba8(p(1), p(3), p(5), alpha)
}

/// The frame as 32×32 RGBA, antialiased (straight alpha, as Windows icons take it).
pub fn draw(k: &Key) -> Vec<u8> {
    draw_sized(k, SIZE)
}

/// The same frame on a square of `size` pixels (the menu's header draws it larger than the tray does).
pub fn draw_sized(k: &Key, size: u32) -> Vec<u8> {
    let mut pm = Pixmap::new(size, size).unwrap();
    let scale = size as f32 / 64.0;
    let t = Transform::from_scale(scale, scale);
    let width = k.width_q as f32 / 4.0;
    let r = OUTER - width / 2.0; // the stroke is centred on its path; Pillow's outline lies inside the box
    let mut paint = Paint::default();
    paint.anti_alias = true;
    paint.set_color(color(&k.colour));
    let stroke = Stroke { width, ..Stroke::default() };
    match k.dashes {
        Some((n, phase, gap)) => {
            let period = 360.0 / n as f32;
            for i in 0..n {
                let a0 = phase as f32 + i as f32 * period;
                let sweep = period - gap as f32;
                if let Some(path) = arc(32.0, 32.0, r, a0, sweep) {
                    pm.stroke_path(&path, &paint, &stroke, t, None);
                }
            }
        }
        None => {
            if let Some(c) = PathBuilder::from_circle(32.0, 32.0, r) {
                pm.stroke_path(&c, &paint, &stroke, t, None);
            }
        }
    }
    if let Some((rq, alpha)) = k.wave {
        paint.set_color(color_a("#ef4444", alpha));
        let thin = Stroke { width: 3.0, ..Stroke::default() };
        if let Some(c) = PathBuilder::from_circle(32.0, 32.0, rq as f32 / 4.0) {
            pm.stroke_path(&c, &paint, &thin, t, None);
        }
    }
    if let Some(needles) = &k.star {
        paint.set_color(color(STAR_COLOUR));
        if let Some(dot) = PathBuilder::from_circle(32.0, 32.0, 3.0) {
            pm.fill_path(&dot, &paint, FillRule::Winding, t, None);
        }
        let needle = Stroke { width: 2.4, line_cap: tiny_skia::LineCap::Round, ..Stroke::default() };
        for (i, len) in needles.iter().enumerate() {
            let a = (i as f32 * 360.0 / needles.len() as f32 - 90.0).to_radians();
            let (c, s) = (a.cos(), a.sin());
            let reach = 3.0 + *len as f32 / 4.0;
            let mut pb = PathBuilder::new();
            pb.move_to(32.0 + 3.0 * c, 32.0 + 3.0 * s);
            pb.line_to(32.0 + reach * c, 32.0 + reach * s);
            if let Some(path) = pb.finish() {
                pm.stroke_path(&path, &paint, &needle, t, None);
            }
        }
    }
    if let Some((c, rq)) = &k.core {
        paint.set_color(color(c));
        if let Some(circle) = PathBuilder::from_circle(32.0, 32.0, *rq as f32 / 4.0) {
            pm.fill_path(&circle, &paint, FillRule::Winding, t, None);
        }
    }
    if let Some((phase, wq)) = k.orbit {
        paint.set_color(color("#e2e8ee"));
        let arc_stroke = Stroke { width: wq as f32 / 4.0, line_cap: tiny_skia::LineCap::Round, ..Stroke::default() };
        if let Some(path) = arc(32.0, 32.0, ORBIT_R, phase as f32, 100.0) {
            pm.stroke_path(&path, &paint, &arc_stroke, t, None);
        }
    }
    // tiny-skia keeps premultiplied alpha; icons want it straight
    pm.pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect()
}

fn arc(cx: f32, cy: f32, r: f32, from_deg: f32, sweep_deg: f32) -> Option<tiny_skia::Path> {
    let steps = ((sweep_deg / 6.0).ceil() as usize).max(2);
    let mut pb = PathBuilder::new();
    for i in 0..=steps {
        let a = (from_deg + sweep_deg * i as f32 / steps as f32).to_radians();
        let (x, y) = (cx + r * a.cos(), cy + r * a.sin());
        if i == 0 {
            pb.move_to(x, y)
        } else {
            pb.line_to(x, y)
        }
    }
    pb.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(ring: Ring, core: Option<Core>) -> State {
        State { ring, core, level: 0.0, acting: false, error: false, compacting: false, vad: false, recog: false }
    }

    fn centre_of(a: &mut Animator, vad: bool, recog: bool, core: Option<Core>, dt: f32) -> String {
        let (k, _) = (0..40).map(|_| a.step(State { vad, recog, ..st(Ring::Listening, core) }, dt / 40.0)).last().unwrap();
        k.core.map(|c| c.0).unwrap_or_default()
    }

    /// The centre shows two flags apart: the voice detector lets voice through and it is recorded (green), the audio
    /// is with recognition (dark green). Both on: green, the detector goes on; recognition coming on while it is on
    /// shows only a short dark-green blink. Blue is the message with the model, purple the voice of Daimo.
    #[test]
    fn the_centre_shows_recording_and_recognising_apart() {
        let c = Centre { recording: "#00ff00".into(), recognising: "#006600".into(), thinking: "#0000ff".into(), speaking: "#ff00ff".into(), blink_s: 0.2 };
        let mut a = Animator::with_centre(c.clone());
        assert_eq!(centre_of(&mut a, true, false, None, 0.5), c.recording, "(1,0) listening and recording");
        assert_eq!(centre_of(&mut Animator::with_centre(c.clone()), false, true, None, 0.5), c.recognising, "(0,1) recognising");
        assert_eq!(centre_of(&mut Animator::with_centre(c.clone()), true, true, None, 0.5), c.recording, "(1,1) green wins");
        // recognition comes on while the detector records: a blink of dark green, then green again
        let mut a = Animator::with_centre(c.clone());
        centre_of(&mut a, true, false, None, 0.5);
        let blink = a.step(State { vad: true, recog: true, ..st(Ring::Listening, None) }, 0.01).0;
        assert_eq!(blink.core.map(|k| k.0).as_deref(), Some(c.recognising.as_str()), "the blink");
        assert_eq!(centre_of(&mut a, true, true, None, 0.3), c.recording, "after blink_s, green");
        assert_eq!(centre_of(&mut Animator::with_centre(c.clone()), false, false, Some(Core::Thinking), 0.5), c.thinking, "the model works on the message");
        assert_eq!(centre_of(&mut Animator::with_centre(c.clone()), true, false, Some(Core::Speaking), 0.5), c.speaking);
        let words = describe(&State { vad: true, ..st(Ring::Listening, None) }, "ru");
        assert!(words.contains(&crate::locale::strings("ru").t("tray.core.recording")), "{words}");
        let words = describe(&State { recog: true, ..st(Ring::Listening, None) }, "en");
        assert!(words.contains(&crate::locale::strings("en").t("tray.core.transcribing")), "{words}");
    }

    #[test]
    fn a_larger_frame_is_the_same_picture_on_more_pixels() {
        let (k, _) = Animator::default().step(st(Ring::Listening, Some(Core::Thinking)), 0.0);
        assert_eq!(draw_sized(&k, SIZE), draw(&k));
        assert_eq!(draw_sized(&k, 64).len(), 64 * 64 * 4);
    }

    #[test]
    fn at_rest_nothing_moves_and_frames_repeat() {
        let mut a = Animator::default();
        let mut last = None;
        for _ in 0..200 {
            last = Some(a.step(st(Ring::Listening, None), 1.0 / 30.0));
        }
        let (k, moving) = last.unwrap();
        assert!(!moving);
        assert_eq!(a.step(st(Ring::Listening, None), 1.0 / 30.0).0, k);
        assert_eq!(k.colour, "#e2e8ee", "the ring is moon-white");
        assert_eq!(k.dashes, None);
        assert!(k.orbit.is_none() && k.wave.is_none());
    }

    #[test]
    fn loading_spins_and_then_slows_into_a_whole_ring() {
        let mut a = Animator::default();
        let (k, moving) = a.step(st(Ring::Loading, None), 0.5);
        assert!(moving && k.dashes.is_some());
        let mut frames = 0;
        loop {
            let (k, moving) = a.step(st(Ring::Listening, None), 1.0 / 60.0);
            frames += 1;
            if !moving {
                assert_eq!(k.dashes, None);
                break;
            }
            assert!(frames < 200, "stops within about a second");
        }
    }

    #[test]
    fn my_voice_thickens_the_ring() {
        let mut a = Animator::default();
        let quiet = (0..30).map(|_| a.step(State { level: 0.01, ..st(Ring::You, None) }, 0.03)).last().unwrap().0;
        let loud = (0..30).map(|_| a.step(State { level: 0.3, ..st(Ring::You, None) }, 0.03)).last().unwrap().0;
        assert!(loud.width_q > quiet.width_q + 20);
    }

    #[test]
    fn the_core_grows_in_with_its_colour() {
        let mut a = Animator::default();
        let k = (0..60).map(|_| a.step(st(Ring::Listening, Some(Core::Thinking)), 0.02)).last().unwrap().0;
        assert_eq!(k.core.as_ref().unwrap().0, "#3b82f6");
        assert!(k.core.unwrap().1 > 40);
    }

    #[test]
    fn a_frame_has_the_ring_and_a_clear_centre() {
        let px = draw(&Key { colour: "#22c55e".into(), width_q: 32, core: None, dashes: None, orbit: None, wave: None, star: None });
        assert_eq!(px.len(), (SIZE * SIZE * 4) as usize);
        let at = |x: u32, y: u32| &px[((y * SIZE + x) * 4) as usize..((y * SIZE + x) * 4 + 4) as usize];
        assert_eq!(at(16, 16)[3], 0, "the centre is clear without a core");
        assert!(at(16, 2)[3] > 200 && at(16, 2)[1] > 150, "the ring at the top is green: {:?}", at(16, 2));
    }

    #[test]
    fn an_arc_runs_round_the_core_only_while_a_command_runs() {
        let mut a = Animator::default();
        let run = State { acting: true, ..st(Ring::Listening, Some(Core::Thinking)) };
        let k = (0..30).map(|_| a.step(run, 0.02)).last().unwrap().0;
        let (p1, w) = k.orbit.expect("the arc is there");
        assert!(w > 8, "and nearly full width");
        let p2 = a.step(run, 0.02).0.orbit.unwrap().0;
        assert_ne!(p1, p2, "it runs");
        let k = (0..100).map(|_| a.step(st(Ring::Listening, None), 0.02)).last().unwrap().0;
        assert!(k.orbit.is_none(), "gone when the command is done");
    }

    #[test]
    fn a_failure_sends_a_red_wave_that_spreads_fast_and_fades() {
        let mut a = Animator::default();
        let bad = State { error: true, ..st(Ring::Listening, None) };
        let first = a.step(bad, 0.016).0.wave.expect("starts at once");
        let later = a.step(bad, 0.1).0.wave.expect("still there");
        assert!(later.0 > first.0, "spreads outwards");
        assert!(later.1 < first.1, "and fades");
        let mut frames = 0;
        while a.step(bad, 0.016).0.wave.is_some() {
            frames += 1;
            assert!(frames < 120, "gone within two seconds, once only");
        }
        assert!(a.step(bad, 0.016).0.wave.is_none(), "one failure, one wave");
        a.step(st(Ring::Listening, None), 0.016);
        assert!(a.step(bad, 0.016).0.wave.is_some(), "the next failure sends the next");
    }

    #[test]
    fn a_cut_in_turns_the_ring_the_amber_of_the_closed_microphone_fast_and_back_slowly() {
        let mut a = Animator::default();
        for _ in 0..60 {
            a.step(st(Ring::Listening, None), 0.016);
        }
        let first = a.step(st(Ring::Barge, None), 0.016).0.colour;
        assert_ne!(first, "#e2e8ee", "already turning");
        assert_ne!(first, AMBER, "but not in one jump");
        let after = (0..10).map(|_| a.step(st(Ring::Barge, None), 0.016)).last().unwrap().0.colour;
        assert_eq!(after, AMBER, "amber within a fifth of a second");
        assert_eq!(a.step(st(Ring::Paused, None), 0.0).0.colour, AMBER, "the same as the closed microphone");
        let back = (0..200).map(|_| a.step(st(Ring::Listening, None), 0.016)).last().unwrap().0;
        assert_eq!(back.colour, "#e2e8ee");
    }

    #[test]
    fn a_star_of_soft_needles_swells_round_while_the_context_is_compacted_and_dies_away_after() {
        let mut a = Animator::default();
        let run = State { compacting: true, ..st(Ring::Listening, Some(Core::Thinking)) };
        let mut heads = Vec::new();
        let mut last = None;
        for i in 0..250 {
            let (k, moving) = a.step(run, 0.016);
            assert!(moving);
            if i > 100 {
                let needles = k.star.clone().expect("the star is up");
                let (head, _) = needles.iter().enumerate().max_by_key(|(_, l)| **l).unwrap();
                heads.push(head);
            }
            last = Some(k);
        }
        let k = last.unwrap();
        let needles = k.star.unwrap();
        assert!(needles.iter().max().unwrap() - needles.iter().min().unwrap() >= 8, "needles of different lengths: {needles:?}");
        assert!(k.core.is_none(), "the star stands in for the core");
        heads.dedup();
        assert!(heads.len() >= 4, "the swell travels round the star: {heads:?}");
        for _ in 0..300 {
            a.step(st(Ring::Listening, None), 0.016);
        }
        let (k, _) = a.step(st(Ring::Listening, None), 0.016);
        assert!(k.star.is_none(), "gone when the compaction is over");
    }

    #[test]
    fn the_star_stays_bounded_even_when_a_frame_is_slow() {
        let mut a = Animator::default();
        let run = State { compacting: true, ..st(Ring::Listening, None) };
        for _ in 0..200 {
            a.step(run, 0.2);
        }
        let (k, _) = a.step(run, 0.2);
        assert!(k.star.unwrap().iter().all(|l| *l <= (2.5 + 8.0 * 1.2) as i32 * 4 + 1));
    }

    /// A look at the star on a dark ground: TUTOR_PREVIEW_DIR=<dir> cargo test star_preview -- --ignored
    #[test]
    #[ignore = "draws a PNG for a look"]
    fn star_preview() {
        let dir = std::path::PathBuf::from(std::env::var("TUTOR_PREVIEW_DIR").expect("TUTOR_PREVIEW_DIR"));
        let mut a = Animator::default();
        let run = State { compacting: true, ..st(Ring::Listening, None) };
        let mut sheet = Pixmap::new(256 * 4, 256).unwrap();
        sheet.fill(Color::from_rgba8(28, 33, 38, 255));
        for i in 0..4 {
            for _ in 0..40 {
                a.step(run, 0.016);
            }
            let (k, _) = a.step(run, 0.016);
            let rgba = draw_sized(&k, 256);
            let mut frame = Pixmap::new(256, 256).unwrap();
            for (dst, src) in frame.pixels_mut().iter_mut().zip(rgba.chunks_exact(4)) {
                *dst = tiny_skia::ColorU8::from_rgba(src[0], src[1], src[2], src[3]).premultiply();
            }
            sheet.draw_pixmap(i * 256, 0, frame.as_ref(), &tiny_skia::PixmapPaint::default(), Transform::identity(), None);
        }
        sheet.save_png(dir.join("star.png")).unwrap();
    }

    #[test]
    fn the_core_breathes_while_the_model_thinks_and_is_still_otherwise() {
        let mut a = Animator::default();
        let radii: Vec<i32> = (0..300).map(|_| a.step(st(Ring::Listening, Some(Core::Thinking)), 0.02).0.core.unwrap().1).collect();
        let (lo, hi) = (radii.iter().skip(60).min().unwrap(), radii.iter().skip(60).max().unwrap());
        assert!(hi - lo >= 6, "it breathes: {lo}..{hi}");
        let mut b = Animator::default();
        let still: Vec<i32> = (0..300).map(|_| b.step(st(Ring::Listening, Some(Core::Speaking)), 0.02).0.core.unwrap().1).collect();
        assert_eq!(still.iter().skip(60).min(), still.iter().skip(60).max());
    }

    #[test]
    fn the_state_in_words_adds_the_command_and_the_error() {
        let s = State { acting: true, error: true, ..st(Ring::Listening, Some(Core::Thinking)) };
        assert_eq!(describe(&s, "ru"), "Daimo: слушает, сообщение у модели, она работает, выполняет команду, ошибка команды");
        assert_eq!(describe(&s, "en"), "Daimo: listening, the model is working on the message, running a command, command failed");
    }

    #[test]
    fn the_tooltip_says_it_in_words() {
        assert_eq!(words(Ring::Listening, Some(Core::Speaking), "ru"), "Daimo: слушает, говорит");
        assert_eq!(words(Ring::Off, None, "en"), "Daimo: off, F9 turns it on");
    }
}

#[cfg(test)]
mod me_tests {
    use super::*;

    fn hex(c: &str) -> (u8, u8, u8) {
        let v = |i: usize| u8::from_str_radix(&c[i..i + 2], 16).unwrap();
        (v(1), v(3), v(5))
    }

    #[test]
    fn my_own_voice_turns_the_ring_warm_pink_and_thickens_it_like_a_voice() {
        let mut a = Animator::default();
        let me = |level| State { ring: Ring::Me, core: None, level, acting: false, error: false, compacting: false, vad: false, recog: false };
        let quiet = (0..30).map(|_| a.step(me(0.01), 0.03)).last().unwrap().0;
        let (k, moving) = (0..30).map(|_| a.step(me(0.3), 0.03)).last().unwrap();
        let (r, g, b) = hex(&k.colour);
        assert!(r > 230 && r > b && b > g && g > 120, "warm pink, not red or violet: {}", k.colour);
        assert!(k.width_q > quiet.width_q + 20, "as thick as I am loud");
        assert!(moving);
    }

    #[test]
    fn the_tray_says_in_words_that_it_is_my_voice() {
        for lang in ["ru", "en"] {
            let w = words(Ring::Me, None, lang);
            assert!(!w.contains("tray.ring") && w != words(Ring::You, None, lang), "{lang}: {w}");
        }
    }
}
