//! Where the time to the first sound goes: the connection, then the request to its first audio; and whether a
//! connection opened ahead still answers after waiting idle (as it would while the model thinks).
//!   cargo run --release -p voice --example phases

use std::time::{Duration, Instant};

use tokio::sync::mpsc;
use voice::edge::{connect, speak, Request};

const TEXT: &str = "Смотри, размерность после reshape,";

async fn once(idle: Duration) -> Result<(f64, f64), String> {
    let t0 = Instant::now();
    let ws = connect(Duration::from_secs(10)).await.map_err(|e| e.to_string())?;
    let connected = t0.elapsed().as_secs_f64();
    tokio::time::sleep(idle).await;
    let req = Request { text: TEXT.into(), voice: "ru-RU-SvetlanaNeural".into(), rate_percent: 100 };
    let (tx, mut rx) = mpsc::channel(64);
    let t1 = Instant::now();
    tokio::spawn(async move {
        if let Err(e) = speak(ws, &req, &tx, Duration::from_secs(10)).await {
            let _ = tx.send(Err(e)).await;
        }
    });
    match rx.recv().await {
        Some(Ok(_)) => Ok((connected, t1.elapsed().as_secs_f64())),
        Some(Err(e)) => Err(e.to_string()),
        None => Err("closed".into()),
    }
}

/// Sentences one after another, each next connection opened while the one before still streams.
async fn chain() {
    println!("| sentence | request to first audio, s | to the last chunk, s |");
    println!("|---:|---:|---:|");
    let mut next = Some(tokio::spawn(connect(Duration::from_secs(10))));
    for i in 0..8 {
        let ws = next.take().unwrap().await.unwrap();
        let ws = match ws {
            Ok(ws) => ws,
            Err(e) => {
                println!("| {i} | connect error: {e} | |");
                next = Some(tokio::spawn(connect(Duration::from_secs(10))));
                continue;
            }
        };
        let req = Request { text: TEXT.into(), voice: "ru-RU-SvetlanaNeural".into(), rate_percent: 100 };
        let (tx, mut rx) = mpsc::channel(64);
        let t1 = Instant::now();
        let streaming = tokio::spawn(async move { speak(ws, &req, &tx, Duration::from_secs(10)).await });
        let first = match rx.recv().await {
            Some(Ok(_)) => format!("{:.2}", t1.elapsed().as_secs_f64()),
            Some(Err(e)) => format!("error: {e}"),
            None => "closed".into(),
        };
        next = Some(tokio::spawn(connect(Duration::from_secs(10)))); // while this one streams
        while rx.recv().await.is_some() {}
        let end = match streaming.await.unwrap() {
            Ok(()) => format!("{:.2}", t1.elapsed().as_secs_f64()),
            Err(e) => format!("error: {e}"),
        };
        println!("| {i} | {first} | {end} |");
    }
}

#[tokio::main]
async fn main() {
    if std::env::args().nth(1).as_deref() == Some("chain") {
        return chain().await;
    }
    println!("| idle before the request, s | connect, s | request to first audio, s |");
    println!("|---:|---:|---:|");
    let idles: Vec<f64> = std::env::args().skip(1).map(|a| a.parse().unwrap()).collect::<Vec<_>>();
    let idles = if idles.is_empty() { vec![0.0, 0.0, 0.0, 0.0, 0.0, 2.0, 2.0, 5.0, 5.0, 10.0, 20.0] } else { idles };
    for idle in idles {
        match once(Duration::from_secs_f64(idle)).await {
            Ok((c, f)) => println!("| {idle:.0} | {c:.2} | {f:.2} |"),
            Err(e) => println!("| {idle:.0} | error: {e} | |"),
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}
