//! Whisper on the video card: whisper.cpp (CUDA) as whisper-server.exe, spoken to over HTTP on localhost, the
//! phrase sent from memory as a wav. No Python anywhere.

use std::path::PathBuf;
use std::time::Instant;

use asr::whisper::{multipart, parse_reply, wav_bytes, Whisper, WhisperCfg};

fn voice() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice").canonicalize().unwrap()
}

fn take(n: &str) -> Vec<f32> {
    let bytes = std::fs::read(voice().join(format!("bench/takes/{n}.wav"))).unwrap();
    bytes[44..].chunks_exact(2).map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0).collect()
}

fn wer(truth: &str, got: &str) -> (usize, usize) {
    let norm = |s: &str| -> Vec<String> {
        s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
    };
    let (a, b) = (norm(truth), norm(got));
    let mut d: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut prev = d[0];
        d[0] = i;
        for j in 1..=b.len() {
            let cur = d[j];
            d[j] = (prev + usize::from(a[i - 1] != b[j - 1])).min(d[j] + 1).min(d[j - 1] + 1);
            prev = cur;
        }
    }
    (d[b.len()], a.len())
}

#[test]
fn the_wav_is_16_bit_mono_16k_in_memory() {
    let w = wav_bytes(&[0.0, 0.5, -1.0, 2.0]);
    assert_eq!(&w[..4], b"RIFF");
    assert_eq!(&w[8..16], b"WAVEfmt ");
    assert_eq!(u16::from_le_bytes([w[20], w[21]]), 1, "PCM");
    assert_eq!(u16::from_le_bytes([w[22], w[23]]), 1, "mono");
    assert_eq!(u32::from_le_bytes([w[24], w[25], w[26], w[27]]), 16_000);
    assert_eq!(u16::from_le_bytes([w[34], w[35]]), 16, "bits");
    assert_eq!(&w[36..40], b"data");
    assert_eq!(u32::from_le_bytes([w[40], w[41], w[42], w[43]]), 8, "4 samples of 2 bytes");
    let s: Vec<i16> = w[44..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
    assert_eq!(s, vec![0, 16384, -32768, 32767], "full scale is clipped, not wrapped");
    assert_eq!(u32::from_le_bytes([w[4], w[5], w[6], w[7]]) as usize, w.len() - 8);
}

#[test]
fn the_form_carries_the_fields_and_the_file() {
    let body = multipart("XB", &[("language", "ru"), ("temperature", "0.0")], b"WAV");
    let text = String::from_utf8(body).unwrap();
    assert!(text.contains("--XB\r\nContent-Disposition: form-data; name=\"language\"\r\n\r\nru\r\n"));
    assert!(text.contains("name=\"temperature\"\r\n\r\n0.0\r\n"));
    assert!(text.contains("name=\"file\"; filename=\"phrase.wav\"\r\nContent-Type: audio/wav\r\n\r\nWAV\r\n"));
    assert!(text.ends_with("--XB--\r\n"));
}

#[test]
fn the_reply_is_json_with_text_or_an_error() {
    assert_eq!(parse_reply(r#"{"text": " привет, мир\n"}"#).unwrap(), "привет, мир");
    assert_eq!(parse_reply(r#"{"text": ""}"#).unwrap(), "");
    let e = parse_reply(r#"{"error": "failed to process audio"}"#).unwrap_err();
    assert!(e.contains("failed to process audio"), "{e}");
    assert!(parse_reply("not json").is_err());
    assert!(parse_reply(r#"{"other": 1}"#).is_err());
}

#[test]
#[ignore] // needs the video card and 1.6 GB of weights: cargo test -p asr --test whisper -- --ignored --nocapture
fn whisper_on_the_card_hears_my_phrases() {
    let cfg: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(voice().join("config.json")).unwrap()).unwrap();
    let wcfg = WhisperCfg::from_config(&voice(), &cfg).unwrap();
    let t0 = Instant::now();
    let mut w = Whisper::spawn(&wcfg).unwrap();
    eprintln!("loaded in {:.1}s", t0.elapsed().as_secs_f64());
    w.recognize(&take("01")).unwrap(); // the first call warms the kernels
    let (mut errs, mut words, mut secs) = (0, 0, 0.0);
    let mut n = 0;
    for i in 1..=40 {
        let name = format!("{i:02}");
        let Ok(truth) = std::fs::read_to_string(voice().join(format!("bench/takes/{name}.txt"))) else { continue };
        let audio = take(&name);
        let t = Instant::now();
        let got = w.recognize(&audio).unwrap();
        secs += t.elapsed().as_secs_f64();
        let (e, k) = wer(&truth, &got);
        errs += e;
        words += k;
        n += 1;
        eprintln!("{name}: {:.2}s  {got}", t.elapsed().as_secs_f64());
    }
    let rate = errs as f64 / words as f64;
    eprintln!("{n} phrases, mean {:.3}s, WER {:.1} %", secs / n as f64, rate * 100.0);
    assert!(n >= 20, "the phrases of the bench are there");
    assert!(secs / (n as f64) < 0.5, "slower than half a second a phrase on the card");
    assert!(rate < 0.25, "WER {rate:.2}");
}

/// The encoder window (whisper_audio_ctx, 20 ms steps): the whole thirty seconds against a window that fits my
/// longest phrase. Prints the mean seconds and WER of the bench at each.
#[test]
#[ignore] // needs the video card and 1.6 GB of weights: cargo test -p asr --test whisper audio_ctx -- --ignored --nocapture
fn audio_ctx_speed_and_accuracy() {
    let cfg: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(voice().join("config.json")).unwrap()).unwrap();
    for (ac, beam) in [(0u64, 2u64), (0, 1), (500, 1), (500, 5)] {
        let mut wcfg = WhisperCfg::from_config(&voice(), &cfg).unwrap();
        wcfg.audio_ctx = ac;
        wcfg.beam = beam;
        let mut w = Whisper::spawn(&wcfg).unwrap();
        w.recognize(&take("01")).unwrap();
        let (mut errs, mut words, mut secs, mut n) = (0, 0, 0.0, 0);
        for i in 1..=40 {
            let name = format!("{i:02}");
            let Ok(truth) = std::fs::read_to_string(voice().join(format!("bench/takes/{name}.txt"))) else { continue };
            let audio = take(&name);
            let t = Instant::now();
            let got = w.recognize(&audio).unwrap();
            secs += t.elapsed().as_secs_f64();
            let (e, k) = wer(&truth, &got);
            errs += e;
            words += k;
            n += 1;
        }
        eprintln!("audio_ctx {ac}, beam {beam}: mean {:.3}s, WER {:.1} %", secs / n as f64, 100.0 * errs as f64 / words as f64);
    }
}

/// Does recognising a growing prefix of the phrase pay? If the time to recognise does not fall with the length of
/// the audio, the tail left at the end of my voice costs as much as the whole phrase, and recognising on the way
/// buys nothing. Prints, per phrase, the seconds of audio and the seconds spent at a quarter, a half, three quarters
/// and the whole of it, and the words wrong at each cut against the whole phrase's own text.
#[test]
#[ignore] // needs the video card and 1.6 GB of weights: cargo test -p asr --test whisper prefix -- --ignored --nocapture
fn prefix_recognition_cost_by_length() {
    let cfg: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(voice().join("config.json")).unwrap()).unwrap();
    let wcfg = WhisperCfg::from_config(&voice(), &cfg).unwrap();
    let mut w = Whisper::spawn(&wcfg).unwrap();
    w.recognize(&take("01")).unwrap();
    let cuts = [0.25, 0.5, 0.75, 1.0];
    let mut by_cut = vec![(0.0, 0usize); cuts.len()];
    let mut n = 0;
    for i in 1..=40 {
        let name = format!("{i:02}");
        if !voice().join(format!("bench/takes/{name}.txt")).exists() {
            continue;
        }
        let audio = take(&name);
        let whole = w.recognize(&audio).unwrap();
        let mut row = format!("{name}: {:.1}s audio |", audio.len() as f64 / 16_000.0);
        for (k, c) in cuts.iter().enumerate() {
            let part = &audio[..(audio.len() as f64 * c) as usize];
            let t = Instant::now();
            let got = w.recognize(part).unwrap();
            let secs = t.elapsed().as_secs_f64();
            let (e, _) = wer(&whole, &got);
            by_cut[k].0 += secs;
            by_cut[k].1 += e;
            row += &format!(" {:.0}% {secs:.2}s e{e} |", c * 100.0);
        }
        eprintln!("{row}");
        n += 1;
    }
    for (k, c) in cuts.iter().enumerate() {
        eprintln!("cut {:.0}%: mean {:.3}s, words differing from the whole {}", c * 100.0, by_cut[k].0 / n as f64, by_cut[k].1);
    }
    assert!(n >= 20, "the phrases of the bench are there");
}
