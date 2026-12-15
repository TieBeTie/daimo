//! How the speech service answers right now: N requests one after another, the time to the first chunk or the error.

use std::time::{Duration, Instant};

use voice::edge::{stream, Request};

#[tokio::main]
async fn main() {
    let n: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(10);
    for i in 0..n {
        let t0 = Instant::now();
        let req = Request {
            text: "Проверь размерность после reshape.".into(),
            voice: "ru-RU-SvetlanaNeural".into(),
            rate_percent: 100,
        };
        let mut rx = stream(req, Duration::from_secs(10));
        match rx.recv().await {
            Some(Ok(_)) => println!("{i}: first chunk {:.2}s", t0.elapsed().as_secs_f64()),
            Some(Err(e)) => println!("{i}: {e} after {:.2}s", t0.elapsed().as_secs_f64()),
            None => println!("{i}: closed"),
        }
        while rx.recv().await.is_some() {}
    }
}
