//! Native playback: mp3 decoded by symphonia on its own thread, samples handed to the sound card's own callback
//! through a buffer that nothing else holds. In the Python tutor the thread that fed the speakers shared the GIL with
//! recognition and the echo canceller and fell behind by up to 0.8 s; here no other work can delay the callback.

use std::collections::VecDeque;
use std::io::{self, Read};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::{MediaSourceStream, ReadOnlySource};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// What edge-tts sends: 24 kHz mono mp3.
pub const TTS_RATE: u32 = 24_000;
/// Detect quiet onsets at -70 dB rather than waiting for a louder vowel at -50 dB.
const START_THRESHOLD: f32 = 0.000_316;
/// A short pre-roll protects quiet consonants without replaying 50 ms of leading silence.
struct LeadTrim {
    leading: bool,
    keep: usize,
    kept: VecDeque<f32>,
}

impl LeadTrim {
    fn new(rate: u32) -> Self {
        Self { leading: true, keep: rate as usize / 50, kept: VecDeque::new() }
    }

    fn push(&mut self, samples: &[f32]) -> Vec<f32> {
        if !self.leading { return samples.to_vec(); }
        let onset = samples.iter().position(|x| x.abs() > START_THRESHOLD);
        let before = onset.unwrap_or(samples.len());
        self.kept.extend(samples[..before].iter().copied());
        let extra = self.kept.len().saturating_sub(self.keep);
        self.kept.drain(..extra);
        let Some(onset) = onset else { return Vec::new() };
        self.leading = false;
        self.kept.drain(..).chain(samples[onset..].iter().copied()).collect()
    }
}

/// Bytes arriving over a channel, read as one stream; the end of the channel is the end of the stream.
pub struct ChannelReader {
    rx: Mutex<mpsc::Receiver<Vec<u8>>>, // in a mutex only to be Sync, which symphonia asks for; one reader holds it
    buf: Vec<u8>,
    pos: usize,
    stop: Box<dyn Fn() -> bool + Send + Sync>,
}

impl ChannelReader {
    pub fn new(rx: mpsc::Receiver<Vec<u8>>) -> Self {
        Self { rx: Mutex::new(rx), buf: Vec::new(), pos: 0, stop: Box::new(|| false) }
    }

    /// The stream also ends when `stop` says so, within 20 ms, though no chunk has come.
    pub fn until(mut self, stop: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        self.stop = Box::new(stop);
        self
    }
}

impl Read for ChannelReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        while self.pos == self.buf.len() {
            if (self.stop)() {
                return Ok(0);
            }
            match self.rx.get_mut().unwrap().recv_timeout(Duration::from_millis(20)) {
                Ok(chunk) => (self.buf, self.pos) = (chunk, 0),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(0),
            }
        }
        let n = out.len().min(self.buf.len() - self.pos);
        out[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

/// Decodes an mp3 stream into mono samples, handing them on as each frame is ready, with the silence before the
/// speech cut. Returns the sample rate.
pub fn decode_mp3(
    input: impl Read + Send + Sync + 'static,
    mut sink: impl FnMut(&[f32]) -> bool,
) -> Result<u32, String> {
    decode_mp3_rated(input, |x, _| sink(x))
}

/// The same, and the sink also gets the sample rate of the stream (Silero comes at 48 kHz, the online voice at 24).
pub fn decode_mp3_rated(
    input: impl Read + Send + Sync + 'static,
    mut sink: impl FnMut(&[f32], u32) -> bool,
) -> Result<u32, String> {
    let mss = MediaSourceStream::new(Box::new(ReadOnlySource::new(input)), Default::default());
    let mut hint = Hint::new();
    hint.with_extension("mp3");
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|e| format!("not mp3: {e}"))?;
    let mut format = probed.format;
    let track = format.default_track().ok_or("no audio track")?;
    let (track_id, params) = (track.id, track.codec_params.clone());
    let rate = params.sample_rate.unwrap_or(TTS_RATE);
    let mut decoder = symphonia::default::get_codecs()
        .make(&params, &DecoderOptions::default())
        .map_err(|e| format!("no decoder: {e}"))?;
    let mut trim = LeadTrim::new(rate);
    let mut mono = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(_) => break, // the end of the stream
        };
        if packet.track_id() != track_id {
            continue;
        }
        let Ok(decoded) = decoder.decode(&packet) else {
            continue;
        };
        let spec = *decoded.spec();
        let channels = spec.channels.count().max(1);
        let mut buf = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        buf.copy_interleaved_ref(decoded);
        mono.clear();
        mono.extend(buf.samples().chunks(channels).map(|f| f.iter().sum::<f32>() / channels as f32));
        if trim.leading { mono = trim.push(&mono); }
        if mono.is_empty() { continue; }
        if !sink(&mono, rate) {
            break;
        }
    }
    Ok(rate)
}

/// Linear resampling of mono speech to the sound card's rate, keeping its phase between calls.
#[derive(Debug)]
pub struct Resampler {
    step: f64, // input samples per output sample
    pos: f64,  // position of the next output sample, counted from `last`
    last: f32, // the input sample before the current piece
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        Self { step: f64::from(from) / f64::from(to), pos: 1.0, last: 0.0 }
    }

    pub fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        // index 0 is `last`, index k is input[k - 1]
        let at = |k: usize, last: f32| if k == 0 { last } else { input[k - 1] };
        while self.pos <= input.len() as f64 {
            let k = self.pos.floor() as usize;
            let frac = (self.pos - k as f64) as f32;
            let a = at(k, self.last);
            let b = if k < input.len() { input[k] } else { a };
            out.push(a + (b - a) * frac);
            self.pos += self.step;
        }
        self.pos -= input.len() as f64;
        if let Some(&x) = input.last() {
            self.last = x;
        }
    }
}

struct Shared {
    queue: VecDeque<f32>,  // mono at the card's rate
    played: VecDeque<f32>, // the last tenth of a second played, for the loudness
    broken: bool,          // the card reported an error: the device is gone
    called: Option<Instant>, // the card's last call for samples, while it had some to play
    late: crate::trace::Late,
}

/// The speakers, kept open. Samples go into a queue the card's callback empties; [`Player::clear`] empties it at once.
/// The sound card's stream lives on a thread of its own (it may not move between threads); dropping the player ends it.
pub struct Player {
    shared: Arc<Mutex<Shared>>,
    rate: u32,
    device: String,
    /// the speakers chosen in the menu (config.json speaker_device), None: the default of Windows
    choice: Arc<Mutex<Option<String>>>,
    _keep: mpsc::Sender<()>,
}

impl Player {
    /// The default output as it is now.
    pub fn open() -> Result<Self, String> {
        Self::open_with(Arc::new(Mutex::new(None)))
    }

    /// The speakers chosen in `choice`, or the default when none is chosen or the chosen ones are gone.
    pub fn open_with(choice: Arc<Mutex<Option<String>>>) -> Result<Self, String> {
        let wanted = choice.lock().unwrap().clone();
        let shared = Arc::new(Mutex::new(Shared { queue: VecDeque::new(), played: VecDeque::new(), broken: false, called: None, late: Default::default() }));
        let (ready_tx, ready_rx) = mpsc::channel();
        let (keep_tx, keep_rx) = mpsc::channel::<()>();
        let s = shared.clone();
        std::thread::Builder::new()
            .name("speakers".into())
            .spawn(move || match start_stream(s, wanted.as_deref()) {
                Ok((stream, rate, name)) => {
                    let _ = ready_tx.send(Ok((rate, name)));
                    let _ = keep_rx.recv(); // until the player is dropped
                    drop(stream);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            })
            .map_err(|e| e.to_string())?;
        let (rate, device) = ready_rx.recv().map_err(|e| e.to_string())??;
        Ok(Self { shared, rate, device, choice, _keep: keep_tx })
    }

    /// Whether the output it should play to is still the one this player opened (headphones may have been put on,
    /// other speakers chosen in the menu) and it has not reported an error (unplugged).
    pub fn is_current(&self) -> bool {
        let wanted = self.choice.lock().unwrap().clone();
        !self.shared.lock().unwrap().broken
            && output_device(wanted.as_deref()).and_then(|d| d.name().ok()).as_deref() == Some(&self.device)
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn push(&self, samples: &[f32]) {
        self.shared.lock().unwrap().queue.extend(samples);
    }

    /// Seconds of speech still queued.
    pub fn queued(&self) -> f64 {
        self.shared.lock().unwrap().queue.len() as f64 / f64::from(self.rate)
    }

    /// Silences at once what is queued: I cut in.
    pub fn clear(&self) {
        self.shared.lock().unwrap().queue.clear();
    }

    /// The card's late calls since the last time asked (trace.rs).
    pub fn take_late(&self) -> crate::trace::Late {
        std::mem::take(&mut self.shared.lock().unwrap().late)
    }

    /// How loud the speakers play now: the RMS of the last tenth of a second.
    pub fn level(&self) -> f32 {
        let g = self.shared.lock().unwrap();
        if g.played.is_empty() {
            return 0.0;
        }
        (g.played.iter().map(|x| x * x).sum::<f32>() / g.played.len() as f32).sqrt()
    }

    /// Waits until what is queued has played, or until `stop` says to stop waiting.
    pub fn drain(&self, stop: impl Fn() -> bool) {
        let t0 = Instant::now();
        while self.queued() > 0.0 && !stop() && t0.elapsed() < Duration::from_secs(120) {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// The speakers of this name, or the default ones when no name is given or they are gone.
fn output_device(wanted: Option<&str>) -> Option<cpal::Device> {
    let host = cpal::default_host();
    wanted
        .and_then(|wanted| {
            find_named_output(host.devices().ok()?, wanted, |d| d.name().ok(), |d| d.default_output_config().is_ok())
        })
        .or_else(|| host.default_output_device())
}

fn find_named_output<D>(
    mut devices: impl Iterator<Item = D>,
    wanted: &str,
    name_of: impl Fn(&D) -> Option<String>,
    mut can_play: impl FnMut(&D) -> bool,
) -> Option<D> {
    // Opening an audio client to query a format is much slower than reading the device name.
    devices.find(|device| name_of(device).as_deref() == Some(wanted) && can_play(device))
}

fn start_stream(shared: Arc<Mutex<Shared>>, wanted: Option<&str>) -> Result<(cpal::Stream, u32, String), String> {
    let device = output_device(wanted).ok_or("no output device")?;
    let name = device.name().unwrap_or_default();
    let config = device.default_output_config().map_err(|e| e.to_string())?;
    let (rate, channels) = (config.sample_rate().0, config.channels() as usize);
    let (s, broken) = (shared.clone(), shared);
    let tenth = rate as usize / 10;
    let stream = device
        .build_output_stream(
            &config.into(),
            move |out: &mut [f32], _| {
                let mut g = s.lock().unwrap();
                // a call that came more than two buffers late while there was sound to play is a hole (trace.rs)
                let now = Instant::now();
                if g.queue.is_empty() {
                    g.called = None;
                } else {
                    if let Some(over) = g.called.and_then(|t| crate::trace::late_by((now - t).as_secs_f64(), out.len() / channels, rate)) {
                        g.late.add(over);
                    }
                    g.called = Some(now);
                }
                for frame in out.chunks_mut(channels) {
                    let x = g.queue.pop_front().unwrap_or(0.0);
                    frame.fill(x);
                    g.played.push_back(x);
                }
                let extra = g.played.len().saturating_sub(tenth);
                g.played.drain(..extra);
            },
            move |e| {
                eprintln!("speakers: {e}");
                broken.lock().unwrap().broken = true; // unplugged: the speaker opens the output again
            },
            None,
        )
        .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((stream, rate, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_matching_devices_are_checked_for_playback() {
        let devices = [("Other speakers", true), ("Headphones", false), ("Headphones", true)];
        let mut checked = Vec::new();
        let found = find_named_output(devices.into_iter(), "Headphones", |d| Some(d.0.into()), |d| {
            checked.push(*d);
            d.1
        });
        assert_eq!(found, Some(("Headphones", true)));
        assert_eq!(checked, [("Headphones", false), ("Headphones", true)]);
    }

    #[test]
    fn absent_named_output_does_not_check_formats() {
        let mut checked = 0;
        let found = find_named_output(["Speakers"].into_iter(), "Headphones", |d| Some((*d).into()), |_| {
            checked += 1;
            true
        });
        assert_eq!(found, None);
        assert_eq!(checked, 0);
    }

    #[cfg(windows)]
    fn assert_fast_output_validation(choice: String, expected: &str) {
        let player = Player::open_with(Arc::new(Mutex::new(Some(choice)))).expect("open audio output");
        assert_eq!(player.device, expected);
        let started = Instant::now();
        assert!(player.is_current());
        let elapsed = started.elapsed();
        eprintln!("output validation for {expected}: {elapsed:?}");
        assert!(elapsed < Duration::from_millis(200), "output validation took {elapsed:?}");
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "timing check on real Windows audio devices; set DAIMO_TEST_SPEAKER to the selected speaker"]
    fn windows_output_validation_is_fast_for_a_named_speaker() {
        let name = std::env::var("DAIMO_TEST_SPEAKER").expect("name of a connected audio output");
        assert_fast_output_validation(name.clone(), &name);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "timing check on a real Windows audio system with a default output"]
    fn windows_output_validation_is_fast_when_a_named_speaker_is_missing() {
        let default = cpal::default_host().default_output_device().unwrap().name().unwrap();
        assert_fast_output_validation("DAIMO test: absent audio output".into(), &default);
    }

    #[test]
    fn speech_onset_keeps_twenty_ms_across_packet_boundaries() {
        let mut trim = LeadTrim::new(48_000);
        assert!(trim.push(&vec![0.0; 4_800]).is_empty());
        let mut onset = vec![0.0001; 240]; // a very quiet onset below the threshold
        onset.extend([0.05, 0.1]);
        let first = trim.push(&onset);
        assert_eq!(first.len(), 962, "20 ms at 48 kHz plus the first loud samples");
        assert_eq!(&first[720..960], &onset[..240], "keep the quiet onset intact");
        assert_eq!(trim.push(&[0.0, 0.0, 0.2]), [0.0, 0.0, 0.2], "internal pauses remain intact");
    }

    #[test]
    fn silent_audio_is_never_emitted_as_a_false_speech_start() {
        let mut trim = LeadTrim::new(24_000);
        for _ in 0..30 { assert!(trim.push(&[0.0; 576]).is_empty()); }
        assert!(trim.kept.len() <= 480, "bounded pre-roll");
    }

    #[test]
    fn a_long_quiet_consonant_is_not_mistaken_for_initial_silence() {
        let mut trim=LeadTrim::new(24_000);
        assert!(trim.push(&[0.0;2400]).is_empty());
        let quiet=vec![0.001;2400]; // 100 ms at -60 dB, before a loud vowel
        let first=trim.push(&quiet);
        assert!(first.len()>=quiet.len() && &first[first.len()-quiet.len()..]==quiet.as_slice(),"the whole quiet onset must survive");
        assert_eq!(trim.push(&[0.1]),[0.1]);
    }

    #[test]
    fn doubling_the_rate_keeps_the_shape() {
        let mut r = Resampler::new(24_000, 48_000);
        let mut out = Vec::new();
        r.push(&[0.0, 1.0, 0.0, -1.0], &mut out);
        r.push(&[0.0, 1.0], &mut out);
        assert_eq!(out.len(), 11);
        assert!((out[1] - 0.5).abs() < 1e-6 && (out[2] - 1.0).abs() < 1e-6, "{out:?}");
        assert!((out[10] - 1.0).abs() < 1e-6, "the phase carries over between pieces: {out:?}");
    }

    #[test]
    fn any_ratio_gives_the_right_count() {
        let mut r = Resampler::new(24_000, 44_100);
        let mut out = Vec::new();
        for _ in 0..100 {
            r.push(&[0.1; 240], &mut out);
        }
        assert!((out.len() as i64 - 44_100).abs() <= 2, "{}", out.len());
    }

    #[test]
    fn a_channel_reads_as_one_stream() {
        let (tx, rx) = mpsc::channel();
        tx.send(b"ab".to_vec()).unwrap();
        tx.send(b"cde".to_vec()).unwrap();
        drop(tx);
        let mut s = String::new();
        ChannelReader::new(rx).read_to_string(&mut s).unwrap();
        assert_eq!(s, "abcde");
    }
}
