//! Where to put the voice check of a cut-in: CAM++ on the last 0.8 s (the barge probe) of my voice, alone and mixed
//! with what the microphone also hears while the tutor speaks: the tutor's own voice (what DTLN leaves of it) and
//! noise. My print is the mean of takes 1..10, the rest are scored against it, so are the phrases the core kept from
//! real talks (voice/recordings, after DTLN). Other voices: the speech service saying the same texts.
//!   cargo run --release -p app --example barge_voice

use std::path::PathBuf;
use std::time::Duration;

use asr::speaker::{mean_print, similarity, VoicePrint};
use voice::edge::{self, Request};
use voice::player::{decode_mp3, ChannelReader, Resampler};

const PROBE: usize = 12_800; // 0.8 s at 16 kHz

fn voice_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice").canonicalize().unwrap()
}

fn wav(path: &std::path::Path) -> Vec<f32> {
    let bytes = std::fs::read(path).unwrap();
    bytes[44..].chunks_exact(2).map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0).collect()
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// The loudest 0.8 s of a phrase, on a 0.1 s grid: the probe of a cut-in lies on speech, not on a pause.
fn loudest(a: &[f32]) -> Option<&[f32]> {
    if a.len() < PROBE {
        return None;
    }
    (0..=a.len() - PROBE).step_by(1600).map(|s| &a[s..s + PROBE]).max_by(|x, y| rms(x).total_cmp(&rms(y)))
}

/// `voice` with `other` added so that the voice is `snr_db` louder than it (by rms).
fn mix(voice: &[f32], other: &[f32], snr_db: f32) -> Vec<f32> {
    let gain = rms(voice) / rms(other).max(1e-9) / 10f32.powf(snr_db / 20.0);
    voice.iter().zip(other.iter().cycle()).map(|(v, o)| v + gain * o).collect()
}

fn noise(n: usize, seed: u64) -> Vec<f32> {
    let mut s = seed;
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s >> 40) as f32 / (1u64 << 24) as f32 - 0.5
        })
        .collect()
}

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
    let mut v: Vec<f32> = s.iter().copied().filter(|x| !x.is_nan()).collect();
    if v.is_empty() {
        println!("| {name} | 0 | | | | |");
        return;
    }
    v.sort_by(f32::total_cmp);
    let p = |q: f32| v[((v.len() - 1) as f32 * q).round() as usize];
    println!("| {name} | {} | {:.2} | {:.2} | {:.2} | {:.2} |", v.len(), v[0], p(0.05), p(0.5), v[v.len() - 1]);
}

#[tokio::main]
async fn main() {
    let dir = voice_dir();
    let model = dir.join("models/speaker/3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx");
    let mut vp = VoicePrint::load(&model).unwrap();
    let takes: Vec<(Vec<f32>, String)> = (1..=20)
        .map(|n| {
            let d = dir.join("bench/takes");
            (wav(&d.join(format!("{n:02}.wav"))), std::fs::read_to_string(d.join(format!("{n:02}.txt"))).unwrap())
        })
        .collect();
    let me = mean_print(&takes[..10].iter().map(|(a, _)| vp.print(a).unwrap().unwrap()).collect::<Vec<_>>());
    let mut score = |a: &[f32]| vp.print(a).unwrap().map_or(f32::NAN, |p| similarity(&p, &me));

    let held: Vec<Vec<f32>> = takes[10..].iter().filter_map(|(a, _)| loudest(a).map(<[f32]>::to_vec)).collect();
    let mut real = Vec::new();
    for day in std::fs::read_dir(dir.join("recordings")).unwrap().flatten() {
        if !day.path().is_dir() || day.file_name() == "cache" {
            continue;
        }
        for f in std::fs::read_dir(day.path()).unwrap().flatten() {
            if f.path().extension().is_some_and(|e| e == "wav") {
                if let Some(p) = loudest(&wav(&f.path())) {
                    real.push(p.to_vec());
                }
            }
        }
    }
    let mut tutor = Vec::new();
    for v in ["ru-RU-SvetlanaNeural", "ru-RU-DmitryNeural"] {
        for (_, text) in &takes {
            if let Some(a) = said(text.trim(), v).await {
                if let Some(p) = loudest(&a) {
                    tutor.push(p.to_vec());
                }
            }
        }
    }
    assert!(!tutor.is_empty(), "the speech service gave no audio");

    println!("0.8 s probes; mine: {} held-out takes, {} real phrases; other voice: {}\n", held.len(), real.len(), tutor.len());
    println!("| what | probes | lowest | 5% | median | highest |");
    println!("|---|---:|---:|---:|---:|---:|");
    for (name, set) in [("takes", &held), ("real phrases", &real)] {
        stats(&format!("mine, {name}"), &set.iter().map(|a| score(a)).collect::<Vec<_>>());
        for snr in [12.0, 6.0, 3.0, 0.0] {
            let s: Vec<f32> = set.iter().enumerate().map(|(i, a)| score(&mix(a, &tutor[i % tutor.len()], snr))).collect();
            stats(&format!("mine, {name} + tutor voice, {snr} dB"), &s);
        }
        for snr in [10.0, 3.0] {
            let s: Vec<f32> =
                set.iter().enumerate().map(|(i, a)| score(&mix(a, &noise(PROBE, 7 + i as u64), snr))).collect();
            stats(&format!("mine, {name} + noise, {snr} dB"), &s);
        }
    }
    stats("other voice alone", &tutor.iter().map(|a| score(a)).collect::<Vec<_>>());
    let s: Vec<f32> = tutor.iter().enumerate().map(|(i, a)| score(&mix(a, &noise(PROBE, 99 + i as u64), 3.0))).collect();
    stats("other voice + noise, 3 dB", &s);
    let s: Vec<f32> = tutor.iter().enumerate().map(|(i, a)| score(&mix(a, &tutor[(i + 7) % tutor.len()], 3.0))).collect();
    stats("other voice + tutor voice, 3 dB", &s);
    stats("noise alone", &(0..20).map(|i| score(&noise(PROBE, 1000 + i))).collect::<Vec<_>>());

    // the print made where it is used: the even real phrases (the microphone of every day, after DTLN), the odd scored
    let mut print = |a: &[f32]| vp.print(a).unwrap();
    let me_real = mean_print(&real.iter().step_by(2).filter_map(|a| print(a)).collect::<Vec<_>>());
    let odd: Vec<&Vec<f32>> = real.iter().skip(1).step_by(2).collect();
    let mut score = |a: &[f32]| vp.print(a).unwrap().map_or(f32::NAN, |p| similarity(&p, &me_real));
    println!("\nprint of {} real phrases, scored on the other {}\n", real.len().div_ceil(2), odd.len());
    println!("| what | probes | lowest | 5% | median | highest |");
    println!("|---|---:|---:|---:|---:|---:|");
    stats("mine, real phrases", &odd.iter().map(|a| score(a)).collect::<Vec<_>>());
    for snr in [6.0, 3.0, 0.0] {
        let s: Vec<f32> = odd.iter().enumerate().map(|(i, a)| score(&mix(a, &tutor[i % tutor.len()], snr))).collect();
        stats(&format!("mine, real phrases + tutor voice, {snr} dB"), &s);
    }
    let s: Vec<f32> = odd.iter().enumerate().map(|(i, a)| score(&mix(a, &noise(PROBE, 7 + i as u64), 3.0))).collect();
    stats("mine, real phrases + noise, 3 dB", &s);
    stats("mine, takes", &held.iter().map(|a| score(a)).collect::<Vec<_>>());
    stats("other voice alone", &tutor.iter().map(|a| score(a)).collect::<Vec<_>>());
    let s: Vec<f32> = tutor.iter().enumerate().map(|(i, a)| score(&mix(a, &noise(PROBE, 99 + i as u64), 3.0))).collect();
    stats("other voice + noise, 3 dB", &s);
    stats("noise alone", &(0..20).map(|i| score(&noise(PROBE, 1000 + i))).collect::<Vec<_>>());
}
