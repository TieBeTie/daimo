//! Where the line between my voice and other voices lies: my print is the mean of 10 of my phrases
//! (voice/bench/takes), and the other 10 are scored against it, whole and cut to 1 and 1.5 s of their middle; so are the
//! same 20 texts said by voices of the speech service, Russian and multilingual.
//!   cargo run --release -p app --example speakers

use std::path::PathBuf;
use std::time::{Duration, Instant};

use asr::speaker::{mean_print, similarity, VoicePrint};
use voice::edge::{self, Request};
use voice::player::{decode_mp3, ChannelReader, Resampler};

fn voice_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice").canonicalize().unwrap()
}

fn take(n: usize) -> (Vec<f32>, String) {
    let d = voice_dir().join("bench/takes");
    let bytes = std::fs::read(d.join(format!("{n:02}.wav"))).unwrap();
    let audio = bytes[44..].chunks_exact(2).map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0).collect();
    (audio, std::fs::read_to_string(d.join(format!("{n:02}.txt"))).unwrap().trim().to_string())
}

/// The text said by a voice of the service, at 16 kHz.
async fn said(text: &str, voice: &str) -> Option<Vec<f32>> {
    let mut rx =
        edge::stream(Request { text: text.into(), voice: voice.into(), rate_percent: 0 }, Duration::from_secs(15));
    let mut mp3 = Vec::new();
    while let Some(c) = rx.recv().await {
        mp3.extend(c.ok()?);
    }
    let (tx, crx) = std::sync::mpsc::channel();
    tx.send(mp3).ok()?;
    drop(tx);
    let mut out = Vec::new();
    let mut rs = Resampler::new(24_000, 16_000);
    decode_mp3(ChannelReader::new(crx), |x| {
        rs.push(x, &mut out);
        true
    })
    .ok()?;
    Some(out)
}

fn stats(name: &str, s: &[f32]) {
    let mut v = s.to_vec();
    v.sort_by(f32::total_cmp);
    println!("| {name} | {} | {:.2} | {:.2} | {:.2} |", v.len(), v[0], v[v.len() / 2], v[v.len() - 1]);
}

#[tokio::main]
async fn main() {
    let model = voice_dir().join("models/speaker/3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx");
    let mut vp = VoicePrint::load(&model).unwrap();
    let takes: Vec<_> = (1..=20).map(take).collect();
    let t0 = Instant::now();
    let mine: Vec<Vec<f32>> = takes[..10].iter().map(|(a, _)| vp.print(a).unwrap().unwrap()).collect();
    let per = t0.elapsed().as_secs_f64() / 10.0;
    let secs: f64 = takes[..10].iter().map(|(a, _)| a.len() as f64 / 16_000.0).sum::<f64>() / 10.0;
    let me = mean_print(&mine);
    let score = |vp: &mut VoicePrint, a: &[f32]| vp.print(a).unwrap().map_or(f32::NAN, |p| similarity(&p, &me));

    println!("one print: {:.0} ms for a phrase of {secs:.1} s\n", per * 1000.0);
    println!("| whose | phrases | lowest | median | highest |");
    println!("|---|---:|---:|---:|---:|");
    let rest = &takes[10..];
    stats("mine, whole", &rest.iter().map(|(a, _)| score(&mut vp, a)).collect::<Vec<_>>());
    for s in [1.5, 1.0] {
        let n = (s * 16_000.0) as usize;
        // from the middle: the takes begin with silence, and a phrase the core hears begins with speech
        let cut: Vec<f32> = rest
            .iter()
            .map(|(a, _)| score(&mut vp, &a[(a.len() / 2).saturating_sub(n / 2)..][..n.min(a.len())]))
            .collect();
        stats(&format!("mine, {s} s of the middle"), &cut);
    }
    for v in [
        "ru-RU-SvetlanaNeural",
        "ru-RU-DmitryNeural",
        "en-US-AndrewMultilingualNeural",
        "en-US-AvaMultilingualNeural",
        "de-DE-FlorianMultilingualNeural",
    ] {
        let mut s = Vec::new();
        let mut short = Vec::new();
        for (_, text) in &takes {
            if let Some(a) = said(text, v).await {
                s.push(score(&mut vp, &a));
                short.push(score(&mut vp, &a[..16_000.min(a.len())]));
            }
        }
        if s.is_empty() {
            println!("| {v} | no audio | | | |");
            continue;
        }
        stats(v, &s);
        stats(&format!("{v}, first 1 s"), &short);
    }
}
