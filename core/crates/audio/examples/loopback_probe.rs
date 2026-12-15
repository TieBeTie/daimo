//! Records what the default output plays for a few seconds and prints its loudness: `cargo run -p audio --example loopback_probe`

use std::sync::{Arc, Mutex};
use std::time::Duration;

use audio::echo::RefStream;
use audio::loopback::Loopback;

fn main() {
    let refs = Arc::new(Mutex::new(RefStream::default()));
    let r = refs.clone();
    let _l = Loopback::start(move |x| r.lock().unwrap().feed(x), |n| println!("restarted on {n}")).unwrap();
    println!("recording {}", Loopback::device());
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(200));
        let (v, end) = refs.lock().unwrap().range(0, 1);
        let _ = v;
        println!("samples {end}, level {:.4}", refs.lock().unwrap().level());
    }
}
