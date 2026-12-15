//! `formula [--config config.json] [--provider candle|cuda|tensorrt|cpu] CROP.png...`
//! Prints the LaTeX of each crop and the latency: the cold run (the first, with the graphs warming up) and the median
//! of `bench_runs` warm runs (the number is in config.json).

use std::path::PathBuf;
use std::time::Instant;

use formula::{Config, Formula};

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.total_cmp(b));
    v[v.len() / 2]
}

fn run() -> Result<(), String> {
    let mut config = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("config.json");
    let mut provider = None;
    let mut crops = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--config" => config = PathBuf::from(args.next().ok_or("--config needs a path")?),
            "--provider" => provider = Some(args.next().ok_or("--provider needs a name")?),
            _ => crops.push(PathBuf::from(a)),
        }
    }
    if crops.is_empty() {
        return Err("usage: formula [--config config.json] [--provider candle|cuda|tensorrt|cpu] CROP.png...".into());
    }
    let mut cfg = Config::load(&config)?;
    if let Some(p) = provider {
        cfg.provider = p;
    }
    cfg = cfg.on(cfg!(feature = "cuda"));
    let runs = cfg.bench_runs;
    let t = Instant::now();
    let mut f = Formula::new(cfg.clone())?;
    println!("provider {}, sessions loaded in {:.0} ms", cfg.provider, t.elapsed().as_secs_f64() * 1000.0);
    for path in crops {
        let img = image::open(&path).map_err(|e| format!("{}: {e}", path.display()))?.to_rgb8();
        let cold = f.recognize(&img)?;
        let mut warm = Vec::new();
        let (mut enc, mut dec) = (Vec::new(), Vec::new());
        for _ in 0..runs {
            let r = f.recognize(&img)?;
            warm.push(r.total_ms);
            enc.push(r.encoder_ms);
            dec.push(r.decode_ms);
        }
        println!("{}", path.display());
        println!("  latex: {}", cold.latex);
        println!(
            "  tokens {}{}, cold {:.1} ms, warm median of {} {:.1} ms (encoder {:.1}, decoder {:.1}, preprocessing {:.1})",
            cold.ids.len(),
            if cold.truncated { " (cut by the limit)" } else { "" },
            cold.total_ms,
            runs,
            median(warm),
            median(enc),
            median(dec),
            cold.prep_ms,
        );
    }
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
