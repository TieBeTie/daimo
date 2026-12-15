//! A check of a model on ScreenSpot-v2, beside the Python comparison (D:/Experiments/clicks/eval.py): the share of
//! points inside the target's box, the time of one click and the memory of the card.
//!
//!     click <model dir> <screenspot dir> <cuda|cpu> [<dll dir>…]
//!
//! The dll dirs hold the llama.cpp release, when it is not in the folder of the model.
//!
//! The screenspot dir holds screenspot_{desktop,web}_v2.json and the images under images/screenspotv2_image/.

use std::path::{Path, PathBuf};
use std::process::Command;

use click::{Holo, Runtime};
use serde_json::Value;

/// MiB in use on the card, as nvidia-smi tells it; None without it.
fn card_mib() -> Option<u64> {
    let out = Command::new("nvidia-smi").args(["--query-gpu=memory.used", "--format=csv,noheader,nounits"]).output().ok()?;
    String::from_utf8_lossy(&out.stdout).lines().next()?.trim().parse().ok()
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 4 {
        return Err("click <model dir> <screenspot dir> <cuda|cpu> [<dll dir>…]".into());
    }
    let (model, data) = (Path::new(&args[1]), Path::new(&args[2]));
    let rt = Runtime { provider: args[3].clone(), cuda_device_id: 0, dll_dirs: args[4..].iter().map(PathBuf::from).collect() };
    let before = card_mib();
    let mut c = Holo::new(model, &rt)?;
    let mut times = Vec::new();
    let (mut hits, mut n, mut peak) = (0, 0, 0u64);
    for split in ["desktop", "web"] {
        let file = data.join(format!("screenspot_{split}_v2.json"));
        let rows: Value = serde_json::from_str(&std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?).map_err(|e| e.to_string())?;
        for r in rows.as_array().ok_or("not a list")? {
            let png = data.join("images/screenspotv2_image").join(r["img_filename"].as_str().ok_or("img_filename")?);
            let img = image::open(&png).map_err(|e| format!("{}: {e}", png.display()))?.to_rgb8();
            let target = r["instruction"].as_str().ok_or("instruction")?;
            if n == 0 {
                c.find(&img, target)?; // the first run builds the kernels: not counted
            }
            let found = c.find(&img, target)?;
            let b: Vec<f32> = r["bbox"].as_array().ok_or("bbox")?.iter().filter_map(|v| v.as_f64().map(|f| f as f32)).collect();
            if let Some((x, y)) = found.point {
                hits += (b[0] <= x && x <= b[0] + b[2] && b[1] <= y && y <= b[1] + b[3]) as usize;
            }
            n += 1;
            times.push((found.total_ms, found.prep_ms, found.encoder_ms, found.decode_ms));
            if n % 50 == 0 {
                peak = peak.max(card_mib().unwrap_or(0));
            }
        }
    }
    let median = |i: usize| {
        let mut v: Vec<f64> = times.iter().map(|t| [t.0, t.1, t.2, t.3][i]).collect();
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    println!(
        "{{\"model\": \"{}\", \"n\": {n}, \"all\": {:.1}, \"median_ms\": {:.1}, \"prep_ms\": {:.1}, \"encoder_ms\": {:.1}, \"decode_ms\": {:.1}, \"card_mib\": {}}}",
        model.file_name().unwrap_or_default().to_string_lossy(),
        100.0 * hits as f64 / n as f64,
        median(0),
        median(1),
        median(2),
        median(3),
        peak.saturating_sub(before.unwrap_or(0)),
    );
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
