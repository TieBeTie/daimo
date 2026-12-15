//! Parakeet's encoder is quantized dynamically (MatMulInteger and ConvInteger over DynamicQuantizeLinear). OpenVINO
//! runs neither in int8: it folds the int8 weights into f32 constants, 2.4 GB for 600 M weights. This rewrites each
//! such operation into the float operation over DequantizeLinear of the same int8 weights, the pattern OpenVINO keeps
//! compressed and decompresses inside its kernels.

pub mod weights;

use onnx_protobuf::{ModelProto, NodeProto};
use protobuf::Message;

pub fn read(path: &std::path::Path) -> Result<ModelProto, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    ModelProto::parse_from_bytes(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// The node that produces `name`, if any.
pub fn producer<'a>(nodes: &'a [NodeProto], name: &str) -> Option<&'a NodeProto> {
    nodes.iter().find(|n| n.output.iter().any(|o| o == name))
}

/// The nodes that read `name`.
pub fn consumers<'a>(nodes: &'a [NodeProto], name: &str) -> Vec<&'a NodeProto> {
    nodes.iter().filter(|n| n.input.iter().any(|i| i == name)).collect()
}

/// What the rewrite did.
#[derive(Debug, Default, PartialEq)]
pub struct Rewritten {
    pub matmuls: usize,
    pub convs: usize,
}

/// Every MatMulInteger and ConvInteger over a DynamicQuantizeLinear of a float input becomes MatMul or Conv of that
/// float input and DequantizeLinear of the same int8 weights. The nodes left without readers go.
pub fn rewrite(model: &mut ModelProto) -> Result<Rewritten, String> {
    let g = model.graph.mut_or_insert_default();
    let nodes = std::mem::take(&mut g.node);
    let mut done = Rewritten::default();
    let mut gone = vec![false; nodes.len()];
    let mut dequantized = std::collections::HashSet::new();
    let index = |name: &str| nodes.iter().position(|n| n.output.iter().any(|o| o == name));
    let readers = |name: &str| -> Vec<usize> {
        (0..nodes.len()).filter(|&i| nodes[i].input.iter().any(|x| x == name)).collect()
    };
    for (i, n) in nodes.iter().enumerate() {
        let conv = n.op_type == "ConvInteger";
        if !(conv || n.op_type == "MatMulInteger") {
            continue;
        }
        // x: the float input of the DynamicQuantizeLinear; the scale of the output is its scale times the weights'
        let found = (|| {
            let q = &nodes[index(&n.input[0])?];
            (q.op_type == "DynamicQuantizeLinear" && q.output[0] == n.input[0]).then_some(())?;
            let [cast] = readers(&n.output[0])[..] else { return None };
            (nodes[cast].op_type == "Cast").then_some(())?;
            let [mul] = readers(&nodes[cast].output[0])[..] else { return None };
            let m = &nodes[mul];
            (m.op_type == "Mul").then_some(())?;
            let s = m.input.iter().find(|x| **x != nodes[cast].output[0])?;
            let scales = &nodes[index(s)?];
            (scales.op_type == "Mul").then_some(())?;
            let ws = scales.input.iter().find(|x| **x != q.output[1])?.clone();
            Some((q.input[0].clone(), ws, cast, mul))
        })();
        let Some((x, ws, cast, mul)) = found else {
            continue;
        };
        let w = &n.input[1];
        let wf = format!("{w}_dequantized");
        if dequantized.insert(wf.clone()) {
            let mut dq = NodeProto::new();
            dq.op_type = "DequantizeLinear".into();
            dq.name = wf.clone();
            dq.input = vec![w.clone(), ws, n.input.get(3).cloned().unwrap_or_default()];
            while dq.input.last().is_some_and(|s| s.is_empty()) {
                dq.input.pop();
            }
            dq.output = vec![wf.clone()];
            g.node.push(dq);
        }
        let mut f = NodeProto::new();
        f.op_type = if conv { "Conv" } else { "MatMul" }.into();
        f.name = n.name.trim_end_matches("_quant").to_string();
        f.input = vec![x, wf];
        f.output = vec![nodes[mul].output[0].clone()];
        f.attribute = n.attribute.clone();
        g.node.push(f);
        gone[i] = true;
        gone[cast] = true;
        gone[mul] = true;
        if conv { done.convs += 1 } else { done.matmuls += 1 }
    }
    // the replacement stands where the integer operation stood: its inputs are made before it, its readers after
    let mut fresh = std::mem::take(&mut g.node).into_iter();
    let mut ordered = Vec::with_capacity(nodes.len());
    let replaced: std::collections::HashSet<usize> = (0..nodes.len()).filter(|&i| gone[i] && (nodes[i].op_type == "MatMulInteger" || nodes[i].op_type == "ConvInteger")).collect();
    for (i, n) in nodes.into_iter().enumerate() {
        if replaced.contains(&i) {
            // a DequantizeLinear (if this weight was not seen) and the float operation
            for f in fresh.by_ref() {
                let last = f.op_type != "DequantizeLinear";
                ordered.push(f);
                if last { break; }
            }
        } else if !gone[i] {
            ordered.push(n);
        }
    }
    g.node = ordered;
    drop_dead(g);
    Ok(done)
}

/// Nodes none of whose outputs is read, by a node or as an output of the graph, go, until none is left.
fn drop_dead(g: &mut onnx_protobuf::GraphProto) {
    loop {
        let mut read: std::collections::HashSet<String> = g.output.iter().map(|o| o.name.clone()).collect();
        for n in &g.node {
            read.extend(n.input.iter().cloned());
        }
        let before = g.node.len();
        g.node.retain(|n| n.output.iter().any(|o| read.contains(o)));
        if g.node.len() == before {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use onnx_protobuf::{GraphProto, TensorProto};

    fn node(op: &str, name: &str, inputs: &[&str], outputs: &[&str]) -> NodeProto {
        let mut n = NodeProto::new();
        n.op_type = op.into();
        n.name = name.into();
        n.input = inputs.iter().map(|s| s.to_string()).collect();
        n.output = outputs.iter().map(|s| s.to_string()).collect();
        n
    }

    fn init(name: &str, data_type: i32, dims: &[i64]) -> TensorProto {
        let mut t = TensorProto::new();
        t.name = name.into();
        t.data_type = data_type;
        t.dims = dims.to_vec();
        t
    }

    /// The pattern of the real encoder, as show_the_pattern printed it: DynamicQuantizeLinear, MatMulInteger over
    /// uint8 weights, Cast, Mul by the product of both scales.
    fn dynamic_matmul() -> ModelProto {
        let mut g = GraphProto::new();
        g.node = vec![
            node("DynamicQuantizeLinear", "q", &["x"], &["xq", "xs", "xz"]),
            node("Mul", "scales", &["xs", "ws"], &["s"]),
            node("MatMulInteger", "mm", &["xq", "w", "xz", "wz"], &["yi"]),
            node("Cast", "cast", &["yi"], &["yf"]),
            node("Mul", "scale", &["yf", "s"], &["y"]),
            node("Add", "bias", &["b", "y"], &["out"]),
        ];
        let mut out = onnx_protobuf::ValueInfoProto::new();
        out.name = "out".into();
        g.output = vec![out];
        g.initializer = vec![init("w", 2, &[3, 4]), init("wz", 2, &[]), init("ws", 1, &[]), init("b", 1, &[4])];
        let mut m = ModelProto::new();
        m.graph = protobuf::MessageField::some(g);
        m
    }

    #[test]
    fn a_dynamic_matmul_becomes_a_float_matmul_over_dequantized_int8_weights() {
        let mut m = dynamic_matmul();
        assert_eq!(rewrite(&mut m).unwrap(), Rewritten { matmuls: 1, convs: 0 });
        let g = &m.graph;
        let ops: Vec<&str> = g.node.iter().map(|n| n.op_type.as_str()).collect();
        assert_eq!(ops, ["DequantizeLinear", "MatMul", "Add"], "{ops:?}");
        let dq = &g.node[0];
        assert_eq!(dq.input, ["w", "ws", "wz"]);
        assert_eq!(g.node[1].input, ["x".to_string(), dq.output[0].clone()]);
        assert_eq!(g.node[1].output, ["y"], "the readers of the old output read the new one");
        assert!(g.initializer.iter().any(|t| t.name == "w" && t.data_type == 2), "the weights stay uint8");
    }

    fn encoder() -> Option<ModelProto> {
        let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../voice/models/parakeet-tdt-0.6b-v3-int8/encoder-model.int8.onnx");
        p.exists().then(|| read(&p).expect("reads"))
    }

    /// The real encoder: every integer operation is rewritten and no DynamicQuantizeLinear is left.
    #[test]
    #[ignore = "reads the 650 MB model"]
    fn the_real_encoder_keeps_no_integer_operation() {
        let Some(mut m) = encoder() else { return };
        assert_eq!(rewrite(&mut m).unwrap(), Rewritten { matmuls: 217, convs: 77 });
        for op in ["MatMulInteger", "ConvInteger", "DynamicQuantizeLinear"] {
            assert!(!m.graph.node.iter().any(|n| n.op_type == op), "{op} left");
        }
    }

    /// What surrounds the first MatMulInteger and ConvInteger: printed, to know the pattern to rewrite.
    #[test]
    #[ignore = "prints the real model's pattern"]
    fn show_the_pattern() {
        let Some(m) = encoder() else { return };
        let g = &m.graph;
        let inits: std::collections::HashMap<_, _> = g.initializer.iter().map(|t| (t.name.clone(), t)).collect();
        for op in ["MatMulInteger", "ConvInteger"] {
            let n = g.node.iter().find(|n| n.op_type == op).unwrap();
            eprintln!("== {op} {} inputs {:?} outputs {:?}", n.name, n.input, n.output);
            for i in &n.input {
                if let Some(t) = inits.get(i) {
                    eprintln!("  init {i}: type {} dims {:?} raw {}", t.data_type, t.dims, t.raw_data.len());
                } else if let Some(p) = producer(&g.node, i) {
                    eprintln!("  {i} <- {} {} {:?}", p.op_type, p.name, p.input);
                    for j in &p.input {
                        if let Some(q) = producer(&g.node, j) { eprintln!("     {j} <- {} {:?}", q.op_type, q.input); }
                    }
                }
            }
            let mut front = n.output.clone();
            for _ in 0..3 {
                let mut next = Vec::new();
                for o in &front {
                    for c in consumers(&g.node, o) {
                        let ins: Vec<String> = c.input.iter().map(|i| match inits.get(i) {
                            Some(t) => format!("{i}[init t{} {:?}]", t.data_type, t.dims),
                            None => i.clone(),
                        }).collect();
                        eprintln!("  {o} -> {} {} {:?} -> {:?}", c.op_type, c.name, ins, c.output);
                        next.extend(c.output.clone());
                    }
                }
                front = next;
            }
        }
        let ops: std::collections::BTreeMap<String, usize> = g.node.iter().fold(Default::default(), |mut m, n| {
            *m.entry(n.op_type.clone()).or_default() += 1;
            m
        });
        eprintln!("ops {ops:?}, opset {:?}", m.opset_import.iter().map(|o| (o.domain.clone(), o.version)).collect::<Vec<_>>());
    }
}

#[cfg(test)]
mod scale_probe {
    use super::*;
    #[test]
    #[ignore = "prints the scales of the real model"]
    fn show_scales() {
        let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../voice/models/parakeet-tdt-0.6b-v3-int8/encoder-model.int8.onnx");
        let m = read(&p).unwrap();
        let g = &m.graph;
        let init = |n: &str| g.initializer.iter().find(|t| t.name == n);
        let mut shapes = std::collections::BTreeMap::<String, usize>::new();
        let mut shared = 0;
        for n in g.node.iter().filter(|n| n.op_type == "MatMulInteger" || n.op_type == "ConvInteger") {
            let cast = consumers(&g.node, &n.output[0]);
            let mul = consumers(&g.node, &cast[0].output[0]);
            let s = producer(&g.node, &mul[0].input[1]).unwrap();
            let ws: Vec<String> = s.input.iter().map(|i| match init(i) {
                Some(t) => format!("init t{} {:?} f{} raw{}", t.data_type, t.dims, t.float_data.len(), t.raw_data.len()),
                None => format!("{} from {}", i, producer(&g.node, i).map(|p| p.op_type.as_str()).unwrap_or("input")),
            }).collect();
            *shapes.entry(format!("{} {} {:?}", n.op_type, s.op_type, ws.iter().map(|w| w.split(" from").next().unwrap().chars().filter(|c| !c.is_ascii_alphabetic() || true).collect::<String>()).filter(|w| w.starts_with("init")).collect::<Vec<_>>())).or_default() += 1;
            if consumers(&g.node, &n.input[0]).len() > 1 { shared += 1; }
            let zp = init(&n.input[3]).unwrap();
            if shapes.len() == 1 && shared == 0 { eprintln!("w_zp t{} dims {:?} i32 {:?}", zp.data_type, zp.dims, zp.int32_data); }
        }
        for (k, v) in shapes { eprintln!("{v} x {k}"); }
        eprintln!("integer ops sharing their quantized input: {shared}");
    }
}
