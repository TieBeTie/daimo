//! requant <in.onnx> <out.onnx>: the dynamically quantized model rewritten over DequantizeLinear (see the library).

use protobuf::Message;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [from, to] = &args[..] else {
        eprintln!("usage: requant <in.onnx> <out.onnx>");
        std::process::exit(2);
    };
    let mut m = requant::read(std::path::Path::new(from)).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1)
    });
    let done = requant::rewrite(&mut m).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1)
    });
    let bytes = m.write_to_bytes().expect("serializes");
    std::fs::write(to, &bytes).unwrap_or_else(|e| {
        eprintln!("{to}: {e}");
        std::process::exit(1)
    });
    println!("{} MatMul, {} Conv rewritten, {} bytes", done.matmuls, done.convs, bytes.len());
}
