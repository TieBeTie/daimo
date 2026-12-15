//! The time from a reply's first sentence to its first sound, after the model thought this long with the connection
//! kept fresh from the moment the message went out; silent speakers.
//!   cargo run --release -p voice --example warm

use std::sync::{Arc, Mutex};
use std::time::Duration;

use voice::speaker::{EdgeSynth, Event, Output, Silent, Speaker, Voices};

const REPLY: [&str; 3] = ["Смотри, размерность после reshape,", "у тебя батч стоит не на том месте.", "Проверь ось."];

fn main() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let events = Arc::new(Mutex::new(Vec::new()));
    let e2 = events.clone();
    let speaker = Speaker::new(
        Box::new(EdgeSynth::new(rt.handle().clone(), example_edge())),
        Box::new(|| Arc::new(Silent::default()) as Arc<dyn Output>),
        Voices {
            ru: "ru-RU-SvetlanaNeural".into(),
            ru_spare: "ru-RU-DmitryNeural".into(),
            en: "en-US-AndrewNeural".into(),
        },
        example_speaker(100),
        Box::new(move |e| e2.lock().unwrap().push(e)),
    );
    println!("| round | thinking, s | first sentence to first sound, s | retries and failures |");
    println!("|---:|---|---:|---:|");
    // the model thinks this long before its first sentence: 1.5 s at once, half a minute and more with a tool
    for (round, think) in [1.5, 1.5, 14.0, 14.0, 25.0, 25.0, 45.0, 45.0].into_iter().enumerate() {
        events.lock().unwrap().clear();
        speaker.warm();
        std::thread::sleep(Duration::from_secs_f64(think));
        for s in REPLY {
            speaker.say(s, vec![]);
        }
        while speaker.is_speaking() {
            std::thread::sleep(Duration::from_millis(20));
        }
        let ev = events.lock().unwrap();
        let first = ev.iter().find_map(|e| if let Event::FirstAudio(d) = e { Some(d.as_secs_f64()) } else { None });
        let bad = ev.iter().filter(|e| matches!(e, Event::Retry { .. } | Event::Failed(_))).count();
        println!("| {round} | {think} | {} | {bad} |", first.map_or("none".into(), |f| format!("{f:.2}")));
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
