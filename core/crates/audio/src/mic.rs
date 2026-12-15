//! The default microphone as 16 kHz mono. The sound card's callback only averages the channels and resamples into
//! a queue; whoever ticks takes what has come since.

use std::sync::{mpsc, Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

pub const RATE: u32 = 16_000;

/// Linear resampling of mono audio between any two rates, keeping its phase between pieces.
#[derive(Debug)]
pub struct Resampler {
    step: f64,
    pos: f64,
    last: f32,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        Self { step: f64::from(from) / f64::from(to), pos: 1.0, last: 0.0 }
    }

    pub fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        while self.pos <= input.len() as f64 {
            let k = self.pos.floor() as usize;
            let frac = (self.pos - k as f64) as f32;
            let a = if k == 0 { self.last } else { input[k - 1] };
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

/// The microphone, open. The stream lives on a thread of its own (it may not move between threads); dropping the
/// microphone closes it.
pub struct Mic {
    queue: Arc<Mutex<Vec<f32>>>,
    pub device: String,
    _keep: mpsc::Sender<()>,
}

impl Mic {
    pub fn open() -> Result<Self, String> {
        Self::open_named(None)
    }

    /// The microphone of this name (config.json mic_device), or the default when it is not there.
    pub fn open_named(wanted: Option<String>) -> Result<Self, String> {
        let queue = Arc::new(Mutex::new(Vec::new()));
        let (ready_tx, ready_rx) = mpsc::channel();
        let (keep_tx, keep_rx) = mpsc::channel::<()>();
        let q = queue.clone();
        std::thread::Builder::new()
            .name("microphone".into())
            .spawn(move || match start(q, wanted.as_deref()) {
                Ok((stream, name)) => {
                    let _ = ready_tx.send(Ok(name));
                    let _ = keep_rx.recv();
                    drop(stream);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            })
            .map_err(|e| e.to_string())?;
        let device = ready_rx.recv().map_err(|e| e.to_string())??;
        Ok(Self { queue, device, _keep: keep_tx })
    }

    /// A recording of the microphone (16 kHz mono 16-bit WAV, as voice/recordings keeps them) played in real time in
    /// its place: the same phrases, pauses and noise, to measure the tutor on a talk that already happened.
    pub fn from_wav(path: &std::path::Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let data = bytes.windows(4).position(|w| w == b"data").ok_or("not a WAV file")? + 8;
        let samples: Vec<f32> =
            bytes[data..].chunks_exact(2).map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0).collect();
        let queue = Arc::new(Mutex::new(Vec::new()));
        let (keep_tx, keep_rx) = mpsc::channel::<()>();
        let q = queue.clone();
        std::thread::Builder::new()
            .name("replay".into())
            .spawn(move || {
                let t0 = std::time::Instant::now();
                let mut sent = 0;
                while sent < samples.len() {
                    if let Err(mpsc::RecvTimeoutError::Disconnected) =
                        keep_rx.recv_timeout(std::time::Duration::from_millis(20))
                    {
                        return;
                    }
                    let due = ((t0.elapsed().as_secs_f64() * f64::from(RATE)) as usize).min(samples.len());
                    q.lock().unwrap().extend_from_slice(&samples[sent..due]);
                    sent = due;
                }
                eprintln!("replay: the recording is over");
            })
            .map_err(|e| e.to_string())?;
        Ok(Self { queue, device: format!("the recording {}", path.display()), _keep: keep_tx })
    }

    /// Everything recorded since the last take.
    pub fn take(&self) -> Vec<f32> {
        std::mem::take(&mut *self.queue.lock().unwrap())
    }
}

fn start(queue: Arc<Mutex<Vec<f32>>>, wanted: Option<&str>) -> Result<(cpal::Stream, String), String> {
    let device = crate::devices::input(wanted).ok_or("no microphone")?;
    let name = device.name().unwrap_or_default();
    let config = device.default_input_config().map_err(|e| e.to_string())?;
    let (rate, channels) = (config.sample_rate().0, config.channels() as usize);
    let mut resampler = Resampler::new(rate, RATE);
    let mut mono = Vec::new();
    let mut out = Vec::new();
    let stream = device
        .build_input_stream(
            &config.into(),
            move |data: &[f32], _| {
                mono.clear();
                mono.extend(data.chunks(channels).map(|f| f.iter().sum::<f32>() / channels as f32));
                out.clear();
                resampler.push(&mono, &mut out);
                queue.lock().unwrap().extend_from_slice(&out);
            },
            |e| eprintln!("microphone: {e}"),
            None,
        )
        .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((stream, name))
}

#[cfg(test)]
mod tests {
    use super::Resampler;

    #[test]
    fn forty_eight_to_sixteen_keeps_one_sample_in_three() {
        let mut r = Resampler::new(48_000, 16_000);
        let mut out = Vec::new();
        let input: Vec<f32> = (0..48).map(|i| i as f32).collect();
        r.push(&input, &mut out);
        assert_eq!(out.len(), 16);
        assert_eq!(&out[..3], &[0.0, 3.0, 6.0]);
    }
}
