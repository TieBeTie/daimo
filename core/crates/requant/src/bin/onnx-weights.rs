//! onnx-weights <in.onnx> <out.safetensors>: the weights of Parakeet's int8 model as safetensors (see requant::weights).

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [from, to] = &args[..] else {
        eprintln!("usage: onnx-weights <in.onnx> <out.safetensors>");
        std::process::exit(2);
    };
    let run = || -> Result<usize, String> {
        let w = requant::weights::weights(&requant::read(std::path::Path::new(from))?)?;
        requant::weights::write(std::path::Path::new(to), &w)?;
        Ok(w.len())
    };
    match run() {
        Ok(n) => println!("{n} tensors to {to}"),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1)
        }
    }
}
