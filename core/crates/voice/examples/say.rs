//! Says the given sentences through the real service and the real speakers: `cargo run -p voice --example say -- "Привет." "Как дела?"`

use std::sync::Arc;
use std::time::{Duration, Instant};

use voice::player::Player;
use voice::speaker::{EdgeSynth, Output, Speaker, Voices};

fn main() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let t0 = Instant::now();
    let speaker = Speaker::new(
        Box::new(EdgeSynth::new(rt.handle().clone(), example_edge())),
        Box::new(|| Arc::new(Player::open().expect("speakers")) as Arc<dyn Output>),
        Voices {
            ru: "ru-RU-SvetlanaNeural".into(),
            ru_spare: "ru-RU-DmitryNeural".into(),
            en: "en-US-AndrewNeural".into(),
        },
        example_speaker(100),
        Box::new(move |e| eprintln!("{:6.2}s {e:?}", t0.elapsed().as_secs_f64())),
    );
    for s in std::env::args().skip(1) {
        speaker.say(&s, vec![]);
    }
    while speaker.is_speaking() {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The connection settings of the standard config (voice/config.json edge_*), for this example alone.
fn example_edge() -> voice::speaker::EdgeCfg {
    voice::speaker::EdgeCfg {
        timeout: Duration::from_secs(10),
        fresh: Duration::from_secs(20),
        renew: Duration::from_secs(10),
        expected: Duration::from_secs(60),
        give_up: 2,
        retry_after: Duration::from_secs(1),
        recheck: Duration::from_millis(250),
    }
}

/// The speaker settings of the standard config (rate_percent, speaker_*), for this example alone.
fn example_speaker(rate_percent: i32) -> voice::speaker::SpeakerCfg {
    voice::speaker::SpeakerCfg { rate_percent, attempts: 3, said_keep_s: 60.0, interrupt_keep_s: 180.0, echo_tail_s: 0.3, sound_trace: false }
}
