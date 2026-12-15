//! The weights of an ONNX model as safetensors, for the candle ports: Parakeet's int8 ones and the float ones of the
//! speech detector and the speaker's print. Nothing is requantized: each uint8 weight goes out as it is, with its
//! scale and zero point, under the name of the module that uses it.
//!
//! | in the ONNX graph | in the safetensors |
//! |---|---|
//! | `onnx::MatMul_N_quantized` [in, out], read by `/a/b/MatMul_quant` | `a.b.weight` [out, in], as a Linear keeps it |
//! | `x.weight_quantized` read by a ConvInteger or a Gather | `x.weight`, same shape |
//! | `*_scale`, `*_zero_point` of a weight | `<weight>_scale` f32, `<weight>_zero_point` u8 (i8 for the LSTM) |
//! | an unnamed float through Reshape into `/a/b/..._bias_add` | `a.b.bias` |
//! | the k-th DynamicQuantizeLSTM: W [1, in, 4H], R [1, H, 4H], B [1, 8H], gates i o f c | `<lstm>.k.weight_ih` [4H, in], `.weight_hh` [4H, H], `.bias_ih`, `.bias_hh` [4H], gates i o f c |
//! | the k-th LSTM of a float network | the same names, f32 |
//! | an unnamed float read by the Conv `/a/b/Conv` | `a.b.weight`, `a.b.bias` |
//! | a named float | the same name |
//! | int64 shapes for Reshape | left out |

use std::collections::{BTreeMap, HashMap, HashSet};

use onnx_protobuf::{ModelProto, NodeProto, TensorProto};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dtype {
    U8,
    /// the LSTM's weights and zero points
    I8,
    F32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tensor {
    pub dtype: Dtype,
    pub shape: Vec<usize>,
    pub data: Vec<u8>,
}

/// "/layers.0/feed_forward1/linear1/MatMul_quant" -> "layers.0.feed_forward1.linear1": the node's scope without the
/// operation, a child of a list ("conv/conv.0") written once ("conv.0").
pub fn module_of(node: &str) -> String {
    let parts: Vec<&str> = node.trim_start_matches('/').split('/').collect();
    let mut scope: Vec<&str> = vec![];
    for s in &parts[..parts.len().saturating_sub(1)] {
        match scope.last_mut() {
            Some(prev) if s.strip_prefix(*prev).is_some_and(|rest| rest.starts_with('.')) => *prev = s,
            _ => scope.push(s),
        }
    }
    scope.join(".")
}

const FLOAT: i32 = 1;
const UINT8: i32 = 2;
const INT8: i32 = 3;
const INT64: i32 = 7;

fn size_of(data_type: i32) -> Result<usize, String> {
    match data_type {
        FLOAT => Ok(4),
        UINT8 | INT8 => Ok(1),
        t => Err(format!("onnx type {t} is not float, uint8 or int8")),
    }
}

/// The tensor's bytes, little-endian, however the file keeps them.
fn tensor(t: &TensorProto) -> Result<Tensor, String> {
    let shape: Vec<usize> = t.dims.iter().map(|&d| d as usize).collect();
    let data = if !t.raw_data.is_empty() {
        t.raw_data.clone()
    } else if t.data_type == FLOAT {
        t.float_data.iter().flat_map(|x| x.to_le_bytes()).collect()
    } else {
        t.int32_data.iter().map(|&x| x as u8).collect()
    };
    let want = shape.iter().product::<usize>() * size_of(t.data_type)?;
    if data.len() != want {
        return Err(format!("{}: {} bytes, the shape {shape:?} needs {want}", t.name, data.len()));
    }
    let dtype = match t.data_type {
        FLOAT => Dtype::F32,
        INT8 => Dtype::I8,
        _ => Dtype::U8,
    };
    Ok(Tensor { dtype, shape, data })
}

/// The matrix [rows, cols] of bytes as [cols, rows].
fn transposed(data: &[u8], rows: usize, cols: usize) -> Vec<u8> {
    (0..cols).flat_map(|c| (0..rows).map(move |r| data[r * cols + c])).collect()
}

/// A scale or a zero point of one element, whatever its shape, as a scalar.
fn scalar(t: &TensorProto) -> Result<Tensor, String> {
    let mut s = tensor(t)?;
    if s.shape.iter().product::<usize>() != 1 {
        return Err(format!("{}: one scale for the whole weight was expected, not {:?}", t.name, s.shape));
    }
    s.shape = vec![];
    Ok(s)
}

struct Out<'a> {
    init: HashMap<&'a str, &'a TensorProto>,
    taken: HashSet<&'a str>,
    out: BTreeMap<String, Tensor>,
}

impl<'a> Out<'a> {
    fn take(&mut self, name: &str) -> Result<&'a TensorProto, String> {
        let (&k, &t) = self.init.get_key_value(name).ok_or_else(|| format!("{name}: not an initializer"))?;
        self.taken.insert(k);
        Ok(t)
    }

    /// The weight, its scale and its zero point; `rows_last` turns [in, out] into [out, in].
    fn quantized(&mut self, name: String, w: &str, s: &str, z: &str, rows_last: bool) -> Result<(), String> {
        let mut t = tensor(self.take(w)?)?;
        if rows_last {
            let (rows, cols) = (t.shape[..t.shape.len() - 1].iter().product(), t.shape[t.shape.len() - 1]);
            t = Tensor { dtype: t.dtype, shape: vec![cols, rows], data: transposed(&t.data, rows, cols) };
        }
        let (s, z) = (scalar(self.take(s)?)?, scalar(self.take(z)?)?);
        self.out.insert(format!("{name}_scale"), s);
        self.out.insert(format!("{name}_zero_point"), z);
        self.out.insert(name, t);
        Ok(())
    }

    fn matmul_or_conv(&mut self, n: &NodeProto, weight: usize, rows_last: bool) -> Result<(), String> {
        let Some(q) = n.input.get(weight).filter(|q| self.init.contains_key(q.as_str())) else { return Ok(()) };
        let Some(base) = q.strip_suffix("_quantized") else { return Ok(()) };
        if self.taken.contains(q.as_str()) {
            return Ok(());
        }
        let name = if base.starts_with("onnx::") { format!("{}.weight", module_of(&n.name)) } else { base.to_string() };
        self.quantized(name, q, &format!("{base}_scale"), &format!("{base}_zero_point"), rows_last)
    }

    fn lstm(&mut self, n: &NodeProto, k: usize) -> Result<(), String> {
        let at = |i: usize| n.input.get(i).cloned().ok_or_else(|| format!("{}: input {i} is missing", n.name));
        let p = format!("{}.{k}", module_of(&n.name));
        self.quantized(format!("{p}.weight_ih"), &at(1)?, &at(8)?, &at(9)?, true)?;
        self.quantized(format!("{p}.weight_hh"), &at(2)?, &at(10)?, &at(11)?, true)?;
        self.lstm_bias(&p, &at(3)?)
    }

    fn lstm_bias(&mut self, p: &str, name: &str) -> Result<(), String> {
        let b = tensor(self.take(name)?)?;
        let half = b.data.len() / 2;
        let h4 = half / 4;
        self.out.insert(format!("{p}.bias_ih"), Tensor { dtype: Dtype::F32, shape: vec![h4], data: b.data[..half].to_vec() });
        self.out.insert(format!("{p}.bias_hh"), Tensor { dtype: Dtype::F32, shape: vec![h4], data: b.data[half..].to_vec() });
        Ok(())
    }
}

/// The float LSTM, whose W [1, 4H, in] and R [1, 4H, H] already have the gates in rows.
fn float_lstm(o: &mut Out, n: &NodeProto, k: usize) -> Result<(), String> {
    let at = |i: usize| n.input.get(i).cloned().ok_or_else(|| format!("{}: input {i} is missing", n.name));
    let p = format!("{}.{k}", module_of(&n.name));
    for (i, side) in [(1, "ih"), (2, "hh")] {
        let mut t = tensor(o.take(&at(i)?)?)?;
        if t.shape.len() != 3 || t.shape[0] != 1 {
            return Err(format!("{}: an LSTM of one direction was expected, not {:?}", n.name, t.shape));
        }
        t.shape.remove(0);
        o.out.insert(format!("{p}.weight_{side}"), t);
    }
    o.lstm_bias(&p, &at(3)?)
}

/// Every weight of the model under its module's name.
pub fn weights(model: &ModelProto) -> Result<BTreeMap<String, Tensor>, String> {
    let g = model.graph.as_ref().ok_or("the model has no graph")?;
    let mut o = Out { init: g.initializer.iter().map(|t| (t.name.as_str(), t)).collect(), taken: HashSet::new(), out: BTreeMap::new() };
    let mut lstms = 0;
    for n in &g.node {
        match n.op_type.as_str() {
            "MatMulInteger" => o.matmul_or_conv(n, 1, true)?,
            "ConvInteger" => o.matmul_or_conv(n, 1, false)?,
            "Gather" => o.matmul_or_conv(n, 0, false)?,
            "DynamicQuantizeLSTM" => {
                o.lstm(n, lstms)?;
                lstms += 1;
            }
            "LSTM" => {
                float_lstm(&mut o, n, lstms)?;
                lstms += 1;
            }
            "Conv" => {
                for (i, part) in [(1, "weight"), (2, "bias")] {
                    if let Some(name) = n.input.get(i).filter(|q| q.starts_with("onnx::") && o.init.contains_key(q.as_str())) {
                        let t = tensor(o.take(name)?)?;
                        o.out.insert(format!("{}.{part}", module_of(&n.name)), t);
                    }
                }
            }
            _ => {}
        }
    }
    for t in &g.initializer {
        if o.taken.contains(t.name.as_str()) || t.data_type == INT64 {
            continue;
        }
        if t.data_type != FLOAT {
            return Err(format!("{}: a weight of type {} that no known operation reads", t.name, t.data_type));
        }
        let name = if t.name.starts_with("onnx::") { format!("{}.bias", module_of(&bias_add(&g.node, &t.name)?.name)) } else { t.name.clone() };
        if o.out.insert(name.clone(), tensor(t)?).is_some() {
            return Err(format!("{name}: two tensors under one name"));
        }
    }
    Ok(o.out)
}

/// The Add that an unnamed bias reaches through Reshape and Unsqueeze.
fn bias_add<'a>(nodes: &'a [NodeProto], name: &str) -> Result<&'a NodeProto, String> {
    let mut at = name.to_string();
    for _ in 0..4 {
        let readers = crate::consumers(nodes, &at);
        let [n] = readers[..] else { return Err(format!("{name}: read by {} nodes, not one", readers.len())) };
        match n.op_type.as_str() {
            "Add" => return Ok(n),
            "Reshape" | "Unsqueeze" => at = n.output[0].clone(),
            op => return Err(format!("{name}: reaches {op} {}, not an Add", n.name)),
        }
    }
    Err(format!("{name}: no Add within four nodes"))
}

/// The weights as one safetensors file.
pub fn write(path: &std::path::Path, w: &BTreeMap<String, Tensor>) -> Result<(), String> {
    use safetensors::tensor::TensorView;
    let views = w
        .iter()
        .map(|(k, t)| {
            let dtype = match t.dtype {
                Dtype::U8 => safetensors::Dtype::U8,
                Dtype::I8 => safetensors::Dtype::I8,
                Dtype::F32 => safetensors::Dtype::F32,
            };
            TensorView::new(dtype, t.shape.clone(), &t.data).map(|v| (k.as_str(), v)).map_err(|e| format!("{k}: {e}"))
        })
        .collect::<Result<Vec<_>, String>>()?;
    safetensors::tensor::serialize_to_file(views, None, path).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    use onnx_protobuf::{GraphProto, NodeProto};

    fn node(op: &str, name: &str, inputs: &[&str], outputs: &[&str]) -> NodeProto {
        let mut n = NodeProto::new();
        n.op_type = op.into();
        n.name = name.into();
        n.input = inputs.iter().map(|s| s.to_string()).collect();
        n.output = outputs.iter().map(|s| s.to_string()).collect();
        n
    }

    fn init(name: &str, data_type: i32, dims: &[i64], raw: Vec<u8>) -> TensorProto {
        let mut t = TensorProto::new();
        t.name = name.into();
        t.data_type = data_type;
        t.dims = dims.to_vec();
        t.raw_data = raw;
        t
    }

    fn f32s(v: &[f32]) -> Vec<u8> {
        v.iter().flat_map(|x| x.to_le_bytes()).collect()
    }

    fn model(nodes: Vec<NodeProto>, inits: Vec<TensorProto>) -> ModelProto {
        let mut g = GraphProto::new();
        g.node = nodes;
        g.initializer = inits;
        let mut m = ModelProto::new();
        m.graph = protobuf::MessageField::some(g);
        m
    }

    #[test]
    fn a_module_is_named_by_the_scope_of_its_node() {
        assert_eq!(module_of("/layers.0/feed_forward1/linear1/MatMul_quant"), "layers.0.feed_forward1.linear1");
        assert_eq!(module_of("/pre_encode/conv/conv.0/Conv_quant"), "pre_encode.conv.0");
        assert_eq!(module_of("/joint/joint_net/joint_net.2/MatMul_quant"), "joint.joint_net.2");
        assert_eq!(module_of("/layers.0/conv/depthwise_conv/Conv_output_0_bias_add"), "layers.0.conv.depthwise_conv");
    }

    #[test]
    fn each_weight_goes_out_under_its_module_and_the_int8_stays_as_it_is() {
        let m = model(
            vec![
                node("MatMulInteger", "/layers.0/feed_forward1/linear1/MatMul_quant", &["xq", "onnx::MatMul_1_quantized", "xz", "onnx::MatMul_1_zero_point"], &["y"]),
                node("Reshape", "/layers.0/conv/depthwise_conv/Reshape", &["onnx::Conv_2", "shape"], &["r"]),
                node("Add", "/layers.0/conv/depthwise_conv/Conv_output_0_bias_add", &["c", "r"], &["o"]),
                node("ConvInteger", "/layers.0/conv/pointwise_conv1/Conv_quant", &["xq", "layers.0.conv.pointwise_conv1.weight_quantized", "xz", "layers.0.conv.pointwise_conv1.weight_zero_point"], &["p"]),
            ],
            vec![
                init("onnx::MatMul_1_quantized", 2, &[2, 3], vec![0, 1, 2, 3, 4, 5]),
                init("onnx::MatMul_1_scale", 1, &[], f32s(&[0.5])),
                init("onnx::MatMul_1_zero_point", 2, &[], vec![7]),
                init("onnx::Conv_2", 1, &[2], f32s(&[1.0, 2.0])),
                init("shape", 7, &[1], 2i64.to_le_bytes().to_vec()),
                init("layers.0.conv.pointwise_conv1.weight_quantized", 2, &[2, 1, 1], vec![9, 8]),
                init("layers.0.conv.pointwise_conv1.weight_scale", 1, &[], f32s(&[0.25])),
                init("layers.0.conv.pointwise_conv1.weight_zero_point", 2, &[], vec![3]),
                init("layers.0.norm_out.weight", 1, &[2], f32s(&[3.0, 4.0])),
            ],
        );
        let w = weights(&m).unwrap();
        let t = |dtype, shape: &[usize], data: Vec<u8>| Tensor { dtype, shape: shape.to_vec(), data };
        let want: BTreeMap<String, Tensor> = [
            ("layers.0.feed_forward1.linear1.weight", t(Dtype::U8, &[3, 2], vec![0, 3, 1, 4, 2, 5])),
            ("layers.0.feed_forward1.linear1.weight_scale", t(Dtype::F32, &[], f32s(&[0.5]))),
            ("layers.0.feed_forward1.linear1.weight_zero_point", t(Dtype::U8, &[], vec![7])),
            ("layers.0.conv.depthwise_conv.bias", t(Dtype::F32, &[2], f32s(&[1.0, 2.0]))),
            ("layers.0.conv.pointwise_conv1.weight", t(Dtype::U8, &[2, 1, 1], vec![9, 8])),
            ("layers.0.conv.pointwise_conv1.weight_scale", t(Dtype::F32, &[], f32s(&[0.25]))),
            ("layers.0.conv.pointwise_conv1.weight_zero_point", t(Dtype::U8, &[], vec![3])),
            ("layers.0.norm_out.weight", t(Dtype::F32, &[2], f32s(&[3.0, 4.0]))),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        assert_eq!(w, want);
    }

    /// H = 1, input 2: W [1, 2, 4] read as [in, 4H] goes out [4H, in]; B [1, 8] splits into the input's and the
    /// recurrence's bias.
    #[test]
    fn an_lstm_goes_out_as_its_layer_with_the_gates_in_rows() {
        let m = model(
            vec![node(
                "DynamicQuantizeLSTM",
                "/decoder/dec_rnn/lstm/LSTM_quant",
                &["x", "W", "R", "B", "", "h", "c", "", "Ws", "Wz", "Rs", "Rz"],
                &["y", "yh", "yc"],
            )],
            vec![
                init("W", 2, &[1, 2, 4], vec![0, 1, 2, 3, 4, 5, 6, 7]),
                init("R", 2, &[1, 1, 4], vec![10, 11, 12, 13]),
                init("B", 1, &[1, 8], f32s(&[1., 2., 3., 4., 5., 6., 7., 8.])),
                init("Ws", 1, &[1], f32s(&[0.5])),
                init("Wz", 2, &[1], vec![1]),
                init("Rs", 1, &[1], f32s(&[0.25])),
                init("Rz", 2, &[1], vec![2]),
            ],
        );
        let w = weights(&m).unwrap();
        let p = "decoder.dec_rnn.lstm.0";
        assert_eq!(w[&format!("{p}.weight_ih")], Tensor { dtype: Dtype::U8, shape: vec![4, 2], data: vec![0, 4, 1, 5, 2, 6, 3, 7] });
        assert_eq!(w[&format!("{p}.weight_hh")], Tensor { dtype: Dtype::U8, shape: vec![4, 1], data: vec![10, 11, 12, 13] });
        assert_eq!(w[&format!("{p}.bias_ih")].data, f32s(&[1., 2., 3., 4.]));
        assert_eq!(w[&format!("{p}.bias_hh")].data, f32s(&[5., 6., 7., 8.]));
        assert_eq!(w[&format!("{p}.weight_ih_scale")].data, f32s(&[0.5]));
        assert_eq!(w[&format!("{p}.weight_hh_zero_point")].data, vec![2]);
        assert_eq!(w.len(), 8, "{:?}", w.keys().collect::<Vec<_>>());
    }

    /// A float network (the speech detector, the speaker's print): an unnamed weight goes out under the module of the
    /// Conv that reads it, the LSTM as the int8 one, its gates in rows.
    #[test]
    fn a_float_network_goes_out_under_its_modules() {
        let m = model(
            vec![
                node("Conv", "/head/layer1/layer1.0/conv1/Conv", &["x", "onnx::Conv_1", "onnx::Conv_2"], &["y"]),
                node("Conv", "/tail/Conv", &["y", "tail.weight"], &["z"]),
                node("LSTM", "/decoder/rnn/LSTM", &["z", "onnx::LSTM_3", "onnx::LSTM_4", "onnx::LSTM_5", "", "h", "c"], &["o", "hn", "cn"]),
            ],
            vec![
                init("onnx::Conv_1", 1, &[1, 2, 1], f32s(&[1., 2.])),
                init("onnx::Conv_2", 1, &[1], f32s(&[3.])),
                init("tail.weight", 1, &[1, 1, 1], f32s(&[4.])),
                init("onnx::LSTM_3", 1, &[1, 4, 2], f32s(&[0., 1., 2., 3., 4., 5., 6., 7.])),
                init("onnx::LSTM_4", 1, &[1, 4, 1], f32s(&[0., 1., 2., 3.])),
                init("onnx::LSTM_5", 1, &[1, 8], f32s(&[1., 2., 3., 4., 5., 6., 7., 8.])),
            ],
        );
        let got: Vec<_> = weights(&m).unwrap().into_iter().map(|(k, t)| (k, t.shape, t.data)).collect();
        let want = [
            ("decoder.rnn.0.bias_hh", vec![4], f32s(&[5., 6., 7., 8.])),
            ("decoder.rnn.0.bias_ih", vec![4], f32s(&[1., 2., 3., 4.])),
            ("decoder.rnn.0.weight_hh", vec![4, 1], f32s(&[0., 1., 2., 3.])),
            ("decoder.rnn.0.weight_ih", vec![4, 2], f32s(&[0., 1., 2., 3., 4., 5., 6., 7.])),
            ("head.layer1.0.conv1.bias", vec![1], f32s(&[3.])),
            ("head.layer1.0.conv1.weight", vec![1, 2, 1], f32s(&[1., 2.])),
            ("tail.weight", vec![1, 1, 1], f32s(&[4.])),
        ];
        assert_eq!(got, want.map(|(k, s, d)| (k.to_string(), s, d)));
    }

    fn real(file: &str) -> Option<ModelProto> {
        let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice/models/parakeet-tdt-0.6b-v3-int8").join(file);
        p.exists().then(|| crate::read(&p).expect("reads"))
    }

    /// Every byte of the real models goes out, apart from the shapes for Reshape, and no name stays unnamed.
    #[test]
    #[ignore = "reads the 650 MB model"]
    fn the_real_models_lose_no_weight() {
        for (file, names) in [
            ("encoder-model.int8.onnx", &[("layers.23.feed_forward2.linear2.weight", [1024, 4096]), ("pre_encode.out.weight", [1024, 4096])][..]),
            ("decoder_joint-model.int8.onnx", &[("decoder.dec_rnn.lstm.1.weight_hh", [2560, 640]), ("joint.joint_net.2.weight", [8198, 640]), ("decoder.prediction.embed.weight", [8193, 640])][..]),
        ] {
            let Some(m) = real(file) else { continue };
            let w = weights(&m).unwrap();
            assert!(!w.keys().any(|k| k.contains("onnx::")), "{file}");
            let given: usize = m.graph.initializer.iter().filter(|t| t.data_type != INT64).map(|t| tensor(t).unwrap().data.len()).sum();
            assert_eq!(w.values().map(|t| t.data.len()).sum::<usize>(), given, "{file}");
            for (name, shape) in names {
                assert_eq!(w[*name].shape, shape, "{name}");
            }
        }
    }
}
