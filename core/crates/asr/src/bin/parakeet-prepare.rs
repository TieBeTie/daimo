//! parakeet-prepare <model folder>: candle Parakeet's matrices as Q8_0 beside its int8 safetensors, once, offline
//! (at install or when the model is fetched), so that Daimo only reads them.

fn main() {
    let Some(model) = std::env::args().nth(1) else {
        eprintln!("usage: parakeet-prepare <model folder>");
        std::process::exit(2);
    };
    if let Err(e) = asr::CandleParakeet::prepare(std::path::Path::new(&model)) {
        eprintln!("{e}");
        std::process::exit(1);
    }
    println!("prepared {model}");
}
