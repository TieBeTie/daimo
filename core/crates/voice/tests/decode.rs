use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use voice::player::{decode_mp3, ChannelReader, TTS_RATE};

/// A phrase from the service, saved once: «Проверь размерность.» at +100 %.
const PHRASE: &[u8] = include_bytes!("fixtures/check.mp3");

#[test]
fn the_phrase_decodes_with_its_leading_silence_cut() {
    let mut samples = Vec::new();
    let rate = decode_mp3(std::io::Cursor::new(PHRASE), |s| {
        samples.extend_from_slice(s);
        true
    })
    .unwrap();
    assert_eq!(rate, TTS_RATE);
    let secs = samples.len() as f64 / f64::from(rate);
    assert!((0.5..3.0).contains(&secs), "{secs:.2} s");
    let first_loud = samples.iter().position(|x| x.abs() > 0.003_16).unwrap();
    assert!(first_loud <= TTS_RATE as usize / 20 + 1, "only 50 ms of silence kept, got {first_loud} samples");
}

#[test]
fn it_decodes_while_the_chunks_still_arrive() {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for chunk in PHRASE.chunks(720) {
            tx.send(chunk.to_vec()).unwrap();
            thread::sleep(Duration::from_millis(5));
        }
    });
    let (first_tx, first_rx) = mpsc::channel();
    let t0 = std::time::Instant::now();
    let decoding = thread::spawn(move || {
        let mut sent = false;
        decode_mp3(ChannelReader::new(rx), |_| {
            if !sent {
                first_tx.send(t0.elapsed()).unwrap();
                sent = true;
            }
            true
        })
    });
    let first = first_rx.recv().unwrap();
    decoding.join().unwrap().unwrap();
    let all = PHRASE.len() / 720 * 5;
    assert!(first.as_millis() < all as u128 / 2, "the first samples at {first:?}, the last chunk at about {all} ms");
}

#[test]
fn a_stop_from_the_sink_ends_the_decoding() {
    let mut calls = 0;
    decode_mp3(std::io::Cursor::new(PHRASE), |_| {
        calls += 1;
        false
    })
    .unwrap();
    assert_eq!(calls, 1);
}
