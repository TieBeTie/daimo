//! What the default output plays, by WASAPI loopback (cpal opens an input stream on an output device), as 16 kHz
//! mono that goes on in silence too: WASAPI sends nothing while nothing plays, so the gaps are filled with zeros
//! by the clock, and the count of samples keeps pace with the microphone's. When the default output changes (headphones on Bluetooth, a monitor) it moves
//! there and says so, since the new stream starts a new count of samples.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use crate::mic::{Resampler, RATE};

pub struct Loopback {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

fn default_name() -> Option<String> {
    cpal::default_host().default_output_device().and_then(|d| d.name().ok())
}

impl Loopback {
    /// on_samples: each piece of 16 kHz mono; on_restart(name): the stream began anew on another output.
    pub fn start(
        on_samples: impl Fn(&[f32]) + Send + Sync + 'static,
        on_restart: impl Fn(&str) + Send + 'static,
    ) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        let on_samples = Arc::new(on_samples);
        let (ready_tx, ready_rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("loopback".into())
            .spawn(move || {
                let mut first = true;
                let mut ready = Some(ready_tx);
                while !s.load(Ordering::SeqCst) {
                    let name = default_name().unwrap_or_default();
                    let fed = Arc::new(AtomicU64::new(0));
                    let (f, cb) = (fed.clone(), on_samples.clone());
                    let counted = Arc::new(move |x: &[f32]| {
                        f.fetch_add(x.len() as u64, Ordering::SeqCst);
                        cb(x);
                    });
                    match open(counted) {
                        Ok(stream) => {
                            let t0 = Instant::now();
                            let mut checked = Instant::now();
                            if let Some(r) = ready.take() {
                                let _ = r.send(Ok(()));
                            }
                            if !first {
                                on_restart(&name);
                            }
                            first = false;
                            while !s.load(Ordering::SeqCst) {
                                std::thread::sleep(Duration::from_millis(20));
                                // silence: zeros up to 100 ms behind the clock, so that a packet arriving late fits
                                let due = (t0.elapsed().as_secs_f64() * f64::from(RATE)) as u64;
                                let have = fed.load(Ordering::SeqCst);
                                if have + u64::from(RATE) / 10 < due {
                                    let zeros = vec![0.0f32; (due - u64::from(RATE) / 10 - have) as usize];
                                    fed.fetch_add(zeros.len() as u64, Ordering::SeqCst);
                                    on_samples(&zeros);
                                }
                                if checked.elapsed() > Duration::from_millis(500) {
                                    checked = Instant::now();
                                    if default_name().unwrap_or_default() != name {
                                        break; // another default output: record from there
                                    }
                                }
                            }
                            drop(stream);
                        }
                        Err(e) => {
                            if let Some(r) = ready.take() {
                                let _ = r.send(Err(e));
                                return;
                            }
                            std::thread::sleep(Duration::from_secs(2));
                        }
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        ready_rx.recv().map_err(|e| e.to_string())??;
        Ok(Self { stop, thread: Some(thread) })
    }

    pub fn device() -> String {
        default_name().unwrap_or_default()
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn open(on_samples: Arc<dyn Fn(&[f32]) + Send + Sync>) -> Result<cpal::Stream, String> {
    let device = cpal::default_host().default_output_device().ok_or("no output device")?;
    let config = device.default_output_config().map_err(|e| e.to_string())?;
    let (rate, channels) = (config.sample_rate().0, config.channels() as usize);
    let mut resampler = Resampler::new(rate, RATE);
    let (mut mono, mut out) = (Vec::new(), Vec::new());
    let stream = device
        .build_input_stream(
            &config.into(),
            move |data: &[f32], _| {
                mono.clear();
                mono.extend(data.chunks(channels).map(|f| f.iter().sum::<f32>() / channels as f32));
                out.clear();
                resampler.push(&mono, &mut out);
                on_samples(&out);
            },
            |e| eprintln!("loopback: {e}"),
            None,
        )
        .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}
