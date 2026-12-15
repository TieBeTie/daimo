//! The recognizer kept resident on its own thread: it loads and warms up in the background, answers crops while
//! it lives and frees the video card when the `Worker` is dropped (as the speech recognizer does with the microphone).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

use image::{Rgb, RgbImage};

use crate::{Config, Formula, Recognition};

type Job = (PathBuf, Sender<Result<Recognition, String>>);

pub struct Worker {
    jobs: Mutex<Sender<Job>>,
    ready: Arc<AtomicBool>,
    failure: Arc<Mutex<Option<String>>>,
}

/// A made-up crop for the warming up: a white strip with a dark bar, the size a formula line takes.
fn warmup_crop(cfg: &Config) -> RgbImage {
    let (w, h) = (cfg.image_size, cfg.image_size / 4);
    let mut img = RgbImage::from_pixel(w, h, Rgb([255, 255, 255]));
    for y in h / 3..h * 2 / 3 {
        for x in w / 8..w * 7 / 8 {
            img.put_pixel(x, y, Rgb([0, 0, 0]));
        }
    }
    img
}

impl Worker {
    /// Returns at once; the load and the warming up go on in the background (`is_ready` tells when they are done).
    pub fn spawn(cfg: Config) -> Self {
        let (tx, rx) = channel::<Job>();
        let ready = Arc::new(AtomicBool::new(false));
        let failure = Arc::new(Mutex::new(None));
        let (ready_t, failure_t) = (ready.clone(), failure.clone());
        thread::spawn(move || {
            let mut formula = match Formula::new(cfg.clone()) {
                Ok(f) => f,
                Err(e) => {
                    *failure_t.lock().unwrap() = Some(e);
                    return;
                }
            };
            let crop = warmup_crop(&cfg);
            for _ in 0..cfg.warmup_runs {
                if let Err(e) = formula.recognize_within(&crop, cfg.warmup_time_limit_ms) {
                    *failure_t.lock().unwrap() = Some(e);
                    return;
                }
            }
            ready_t.store(true, Ordering::Release);
            // the loop ends, and the sessions are freed, when the Worker (the sender) is dropped
            while let Ok((path, reply)) = rx.recv() {
                let answer = image::open(&path)
                    .map_err(|e| format!("{}: {e}", path.display()))
                    .and_then(|img| formula.recognize(&img.to_rgb8()));
                let _ = reply.send(answer);
            }
        });
        Self { jobs: Mutex::new(tx), ready, failure }
    }

    pub fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }

    /// Why the load failed, if it did.
    pub fn failure(&self) -> Option<String> {
        self.failure.lock().unwrap().clone()
    }

    /// The LaTeX of one crop file. Does not wait for a load that is still going: it says "loading" at once.
    pub fn recognize(&self, path: &Path) -> Result<Recognition, String> {
        if let Some(e) = self.failure() {
            return Err(format!("formula recognizer failed to load: {e}"));
        }
        if !self.is_ready() {
            return Err("formula recognizer is loading".into());
        }
        let (tx, rx) = channel();
        self.jobs.lock().unwrap().send((path.to_path_buf(), tx)).map_err(|_| "formula recognizer stopped".to_string())?;
        rx.recv().map_err(|_| "formula recognizer stopped".to_string())?
    }
}
