//! Parakeet's FastConformer encoder on candle, from encoder.safetensors (onnx-weights): the arithmetic of
//! encoder-model.int8.onnx, its int8 weights brought to candle's Q8_0 when loaded.

use std::path::Path;

use candle_core::quantized::ggml_file::qtensor_from_ggml;
use candle_core::quantized::{GgmlDType, QMatMul, QTensor};
use candle_core::{DType, Device, Module, Tensor};

use crate::mel::{Features, BANDS};

pub const DIM: usize = 1024;
const HEADS: usize = 8;
const HEAD_DIM: usize = DIM / HEADS;
/// The blocks of the encoder.
pub const LAYERS: usize = 24;
const KERNEL: usize = 9;
const CHANNELS: usize = 256;
const EPS: f32 = 1e-5;

/// The blocks read at once ahead of the computing: reading one (25 MB) takes longer than computing one on the
/// processor, so two readers keep up.
const AHEAD: usize = 2;

pub(crate) fn err(e: candle_core::Error) -> String {
    format!("encoder: {e}")
}

/// What the file gives: the int8 weights dequantized as the ONNX graph does, (w - zero point) * scale, and the
/// matrices as Q8_0. Those are made once, offline (prepare, at install): `<name>.q8_0.safetensors` beside the file
/// holds the matrices as Q8_0 blocks, [out, in / 32 * 34] bytes, and the rest as it is; a load reads it when it is
/// there and otherwise quantizes in memory. A load never writes: the disk is only read while Daimo runs.
///
/// The tensors are read, not mapped: a mapping faults in each 4 KB page on first touch (13.6 ms a block against
/// 7.1 once touched) and leaves the pages in the process; a read copies from the file cache and leaves nothing.
pub(crate) struct File {
    handle: std::fs::File,
    /// name: dtype, shape, the bytes' place in the file
    index: std::collections::HashMap<String, (safetensors::Dtype, Vec<usize>, u64, usize)>,
    prepared: bool,
    /// the bytes of some tensors read already (staged): taken from here, not from the file
    staged: std::collections::HashMap<String, Vec<u8>>,
    /// the matrices made from the int8 weights by this load: name, Q8_0 bytes, [out, in]
    made: std::sync::Mutex<Vec<(String, Vec<u8>, [usize; 2])>>,
}

const Q8_BLOCK: usize = 32;
const Q8_BYTES: usize = 34;

pub(crate) fn prepared_path(file: &Path) -> std::path::PathBuf {
    file.with_extension("q8_0.safetensors")
}

/// A block read ahead: made whole, or only its bytes read.
enum Ahead {
    Made(Layer),
    Read(File),
}

/// One upload to the card at a time: the readers ahead share candle's one stream, and two of them at once hung it.
fn upload(dev: &Device) -> Option<std::sync::MutexGuard<'static, ()>> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    (!dev.is_cpu()).then(|| ONE.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Exactly buf.len() bytes from the given place, from any thread at once.
fn read_at(f: &std::fs::File, mut buf: &mut [u8], mut at: u64) -> std::io::Result<()> {
    while !buf.is_empty() {
        #[cfg(windows)]
        let n = std::os::windows::fs::FileExt::seek_read(f, buf, at)?;
        #[cfg(unix)]
        let n = std::os::unix::fs::FileExt::read_at(f, buf, at)?;
        if n == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        buf = &mut buf[n..];
        at += n as u64;
    }
    Ok(())
}

impl File {
    pub(crate) fn open(file: &Path) -> Result<Self, String> {
        let prepared = prepared_path(file).exists();
        let at = if prepared { prepared_path(file) } else { file.to_path_buf() };
        let bad = |e: &dyn std::fmt::Display| format!("{}: {e}", at.display());
        let handle = std::fs::File::open(&at).map_err(|e| bad(&e))?;
        let mut n = [0u8; 8];
        read_at(&handle, &mut n, 0).map_err(|e| bad(&e))?;
        let n = u64::from_le_bytes(n);
        let mut header = vec![0u8; n as usize];
        read_at(&handle, &mut header, 8).map_err(|e| bad(&e))?;
        let header: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(&header).map_err(|e| bad(&e))?;
        let mut index = std::collections::HashMap::new();
        for (name, t) in header {
            if name == "__metadata__" {
                continue;
            }
            let dtype = match t["dtype"].as_str() {
                Some("F32") => safetensors::Dtype::F32,
                Some("U8") => safetensors::Dtype::U8,
                Some("I8") => safetensors::Dtype::I8,
                d => return Err(bad(&format!("{name}: dtype {d:?}"))),
            };
            let num = |v: &serde_json::Value| v.as_u64().ok_or_else(|| bad(&format!("{name}: not a number")));
            let shape = t["shape"].as_array().ok_or_else(|| bad(&format!("{name}: no shape")))?.iter().map(|v| num(v).map(|d| d as usize)).collect::<Result<_, _>>()?;
            let (start, end) = (num(&t["data_offsets"][0])?, num(&t["data_offsets"][1])?);
            index.insert(name, (dtype, shape, 8 + n + start, (end - start) as usize));
        }
        Ok(File { handle, index, prepared, staged: Default::default(), made: Default::default() })
    }

    /// The tensors whose names start with prefix, read into memory: a File that gives them without the disk, so
    /// that one thread reads and another places them on the card.
    pub(crate) fn stage(&self, prefix: &str) -> Result<File, String> {
        let mut index = std::collections::HashMap::new();
        let mut staged = std::collections::HashMap::new();
        for (name, entry) in self.index.iter().filter(|(n, _)| n.starts_with(prefix)) {
            let (_, _, v) = self.bytes(name).map_err(err)?;
            staged.insert(name.clone(), v);
            index.insert(name.clone(), entry.clone());
        }
        let handle = self.handle.try_clone().map_err(|e| format!("encoder: {e}"))?;
        Ok(File { handle, index, prepared: self.prepared, staged, made: Default::default() })
    }

    fn bytes(&self, name: &str) -> candle_core::Result<(safetensors::Dtype, &[usize], Vec<u8>)> {
        let mut v = vec![];
        let (dtype, shape, ()) = self.with_bytes(name, |b| v = b.to_vec())?;
        Ok((dtype, shape, v))
    }

    /// The tensor's bytes in a buffer kept from one read to the next: a buffer just allocated faults in its pages
    /// as the read fills it, as a mapping did.
    fn with_bytes<R>(&self, name: &str, use_them: impl FnOnce(&[u8]) -> R) -> candle_core::Result<(safetensors::Dtype, &[usize], R)> {
        static BUFFERS: std::sync::Mutex<Vec<Vec<u8>>> = std::sync::Mutex::new(vec![]);
        let (dtype, shape, at, len) = self.index.get(name).ok_or_else(|| candle_core::Error::msg(format!("tensor `{name}` not found")))?;
        if let Some(v) = self.staged.get(name) {
            return Ok((*dtype, shape, use_them(v)));
        }
        let mut buf = BUFFERS.lock().expect("the buffers").pop().unwrap_or_default();
        if buf.len() < *len {
            buf.resize(*len, 0);
        }
        let read = read_at(&self.handle, &mut buf[..*len], *at).map_err(|e| candle_core::Error::msg(format!("{name}: {e}")));
        let r = read.map(|()| use_them(&buf[..*len]));
        BUFFERS.lock().expect("the buffers").push(buf);
        Ok((*dtype, shape, r?))
    }

    /// f32 of a float, uint8 or int8 tensor.
    pub(crate) fn float(&self, name: &str, dev: &Device) -> candle_core::Result<Tensor> {
        let (_, _, t) = self.with_bytes(name, |v| {
            let (dtype, shape, _, _) = &self.index[name];
            let _one = upload(dev);
            match dtype {
                safetensors::Dtype::I8 => Tensor::from_vec(v.iter().map(|&b| f32::from(b as i8)).collect::<Vec<_>>(), shape.as_slice(), dev),
                safetensors::Dtype::U8 => Tensor::from_vec(v.iter().map(|&b| f32::from(b)).collect::<Vec<_>>(), shape.as_slice(), dev),
                _ => Tensor::from_raw_buffer(v, DType::F32, shape, dev),
            }
        })?;
        t
    }

    pub(crate) fn int8(&self, name: &str, dev: &Device) -> candle_core::Result<Tensor> {
        let cpu = &Device::Cpu;
        let z = self.float(&format!("{name}_zero_point"), cpu)?.to_scalar::<f32>()?;
        let s = self.float(&format!("{name}_scale"), cpu)?.to_scalar::<f32>()?;
        ((self.float(name, cpu)? - f64::from(z))? * f64::from(s))?.to_device(dev)
    }

    /// A matrix [out, in] as Q8_0, the way candle multiplies fastest.
    pub(crate) fn linear(&self, name: &str, dev: &Device) -> candle_core::Result<QMatMul> {
        if self.prepared {
            let q8 = format!("{name}.q8_0");
            let shape = &self.index.get(&q8).ok_or_else(|| candle_core::Error::msg(format!("tensor `{q8}` not found")))?.1;
            let (out, row) = (shape[0], shape[1]);
            let (_, _, q) = self.with_bytes(&q8, |v| {
                let _one = upload(dev);
                qtensor_from_ggml(GgmlDType::Q8_0, v, vec![out, row / Q8_BYTES * Q8_BLOCK], dev)
            })?;
            return QMatMul::from_qtensor(q?);
        }
        let w = self.int8(name, &Device::Cpu)?;
        let (out, inp) = (w.dim(0)?, w.elem_count() / w.dim(0)?);
        let q = QTensor::quantize(&w.reshape((out, inp))?, GgmlDType::Q8_0)?;
        let bytes = q.data()?.into_owned();
        let placed = if dev.is_cpu() { q } else { qtensor_from_ggml(GgmlDType::Q8_0, &bytes, vec![out, inp], dev)? };
        self.made.lock().expect("one load at a time").push((name.to_string(), bytes, [out, inp]));
        QMatMul::from_qtensor(placed)
    }

    /// After a load from the int8 file (prepare): the prepared file, written whole under another name first, so
    /// that a run stopped halfway leaves no broken file behind.
    pub(crate) fn write_prepared(self, file: &Path) -> Result<(), String> {
        let made = std::mem::take(&mut *self.made.lock().expect("one load at a time"));
        if self.prepared {
            return Err(format!("{}: already prepared", prepared_path(file).display()));
        }
        let gone: std::collections::HashSet<String> =
            made.iter().flat_map(|(n, _, _)| [n.clone(), format!("{n}_scale"), format!("{n}_zero_point")]).collect();
        let mut rest = vec![];
        for name in self.index.keys().filter(|n| !gone.contains(*n)) {
            let (dtype, shape, v) = self.bytes(name).map_err(err)?;
            rest.push((name.clone(), dtype, shape.to_vec(), v));
        }
        let mut views: Vec<(String, safetensors::tensor::TensorView<'_>)> = vec![];
        for (name, dtype, shape, v) in &rest {
            views.push((name.clone(), safetensors::tensor::TensorView::new(*dtype, shape.clone(), v).map_err(|e| format!("{name}: {e}"))?));
        }
        for (name, bytes, [out, inp]) in &made {
            let view = safetensors::tensor::TensorView::new(safetensors::Dtype::U8, vec![*out, inp / Q8_BLOCK * Q8_BYTES], bytes)
                .map_err(|e| format!("{name}: {e}"))?;
            views.push((format!("{name}.q8_0"), view));
        }
        let to = prepared_path(file);
        let part = to.with_extension("part");
        safetensors::tensor::serialize_to_file(views, None, &part).map_err(|e| format!("{}: {e}", part.display()))?;
        std::fs::rename(&part, &to).map_err(|e| format!("{}: {e}", to.display()))
    }
}

struct Norm(Tensor, Tensor);

impl Norm {
    fn load(f: &File, name: &str, dev: &Device) -> candle_core::Result<Self> {
        Ok(Self(f.float(&format!("{name}.weight"), dev)?, f.float(&format!("{name}.bias"), dev)?))
    }

    fn forward(&self, x: &Tensor) -> candle_core::Result<Tensor> {
        candle_nn::ops::layer_norm(x, &self.0, &self.1, EPS)
    }
}

/// linear2(swish(linear1(x))), no biases.
struct FeedForward(QMatMul, QMatMul);

impl FeedForward {
    fn load(f: &File, name: &str, dev: &Device) -> candle_core::Result<Self> {
        Ok(Self(f.linear(&format!("{name}.linear1.weight"), dev)?, f.linear(&format!("{name}.linear2.weight"), dev)?))
    }

    fn forward(&self, x: &Tensor) -> candle_core::Result<Tensor> {
        self.1.forward(&candle_nn::ops::silu(&self.0.forward(x)?)?)
    }
}

/// One FastConformer block: half a feed-forward, self-attention with relative positions (Transformer-XL), the
/// convolution module, half a feed-forward, a norm.
struct Layer {
    ff1_norm: Norm,
    ff1: FeedForward,
    att_norm: Norm,
    q: QMatMul,
    k: QMatMul,
    v: QMatMul,
    pos: QMatMul,
    out: QMatMul,
    /// [HEADS, 1, HEAD_DIM]
    bias_u: Tensor,
    bias_v: Tensor,
    conv_norm: Norm,
    pointwise1: QMatMul,
    /// [DIM, KERNEL] and [DIM], the batch norm folded in
    depthwise: Tensor,
    depthwise_bias: Tensor,
    pointwise2: QMatMul,
    ff2_norm: Norm,
    ff2: FeedForward,
    out_norm: Norm,
}

impl Layer {
    fn load(f: &File, i: usize, dev: &Device) -> candle_core::Result<Self> {
        let n = |s: &str| format!("layers.{i}.{s}");
        let bias = |s: &str| f.float(&n(s), dev)?.reshape((HEADS, 1, HEAD_DIM));
        Ok(Self {
            ff1_norm: Norm::load(f, &n("norm_feed_forward1"), dev)?,
            ff1: FeedForward::load(f, &n("feed_forward1"), dev)?,
            att_norm: Norm::load(f, &n("norm_self_att"), dev)?,
            q: f.linear(&n("self_attn.linear_q.weight"), dev)?,
            k: f.linear(&n("self_attn.linear_k.weight"), dev)?,
            v: f.linear(&n("self_attn.linear_v.weight"), dev)?,
            pos: f.linear(&n("self_attn.linear_pos.weight"), dev)?,
            out: f.linear(&n("self_attn.linear_out.weight"), dev)?,
            bias_u: bias("self_attn.pos_bias_u")?,
            bias_v: bias("self_attn.pos_bias_v")?,
            conv_norm: Norm::load(f, &n("norm_conv"), dev)?,
            pointwise1: f.linear(&n("conv.pointwise_conv1.weight"), dev)?,
            depthwise: f.int8(&n("conv.depthwise_conv.weight"), dev)?.reshape((DIM, KERNEL))?,
            depthwise_bias: f.float(&n("conv.depthwise_conv.bias"), dev)?,
            pointwise2: f.linear(&n("conv.pointwise_conv2.weight"), dev)?,
            ff2_norm: Norm::load(f, &n("norm_feed_forward2"), dev)?,
            ff2: FeedForward::load(f, &n("feed_forward2"), dev)?,
            out_norm: Norm::load(f, &n("norm_out"), dev)?,
        })
    }

    /// x: [T, DIM]; pos: the positions T-1 .. -(T-1), [2T-1, DIM].
    fn forward(&self, x: &Tensor, pos: &Tensor) -> candle_core::Result<Tensor> {
        let x = (x + (self.ff1.forward(&self.ff1_norm.forward(x)?)? * 0.5)?)?;
        let x = (&x + self.attention(&self.att_norm.forward(&x)?, pos)?)?;
        let x = (&x + self.convolution(&self.conv_norm.forward(&x)?)?)?;
        let x = (&x + (self.ff2.forward(&self.ff2_norm.forward(&x)?)? * 0.5)?)?;
        self.out_norm.forward(&x)
    }

    fn attention(&self, x: &Tensor, pos: &Tensor) -> candle_core::Result<Tensor> {
        let t = x.dim(0)?;
        // [HEADS, rows, HEAD_DIM]
        let heads = |m: &QMatMul, x: &Tensor| m.forward(x)?.reshape((x.dim(0)?, HEADS, HEAD_DIM))?.transpose(0, 1)?.contiguous();
        let (q, k, v, p) = (heads(&self.q, x)?, heads(&self.k, x)?, heads(&self.v, x)?, heads(&self.pos, pos)?);
        let content = q.broadcast_add(&self.bias_u)?.matmul(&k.t()?)?;
        let position = rel_shift(&q.broadcast_add(&self.bias_v)?.matmul(&p.t()?)?)?;
        let att = candle_nn::ops::softmax_last_dim(&((content + position)? / (HEAD_DIM as f64).sqrt())?)?;
        let o = att.matmul(&v)?.transpose(0, 1)?.reshape((t, DIM))?;
        self.out.forward(&o)
    }

    fn convolution(&self, x: &Tensor) -> candle_core::Result<Tensor> {
        let t = x.dim(0)?;
        let h = self.pointwise1.forward(x)?;
        let h = (h.narrow(1, 0, DIM)? * candle_nn::ops::sigmoid(&h.narrow(1, DIM, DIM)?)?)?;
        // depthwise over time, KERNEL / 2 zeros on each side: [T, DIM]
        let padded = h.pad_with_zeros(0, KERNEL / 2, KERNEL / 2)?;
        let w = self.depthwise.t()?.contiguous()?;
        let mut y = self.depthwise_bias.unsqueeze(0)?.broadcast_as((t, DIM))?.contiguous()?;
        for k in 0..KERNEL {
            y = (y + padded.narrow(0, k, t)?.broadcast_mul(&w.narrow(0, k, 1)?)?)?;
        }
        self.pointwise2.forward(&candle_nn::ops::silu(&y)?)
    }
}

/// Transformer-XL's shift, as NeMo does it: [H, T, 2T-1] scores by relative position to [H, T, T] scores by key,
/// row i taking columns T-1-i ..= 2T-2-i.
fn rel_shift(x: &Tensor) -> candle_core::Result<Tensor> {
    let (h, t, p) = x.dims3()?;
    let x = x.pad_with_zeros(2, 1, 0)?.reshape((h, p + 1, t))?;
    x.narrow(1, 1, p)?.reshape((h, t, p))?.narrow(2, 0, t)
}

/// sin and cos of the positions T-1 .. -(T-1), as NeMo's RelPositionalEncoding: [2T-1, DIM].
fn positions(t: usize, dev: &Device) -> candle_core::Result<Tensor> {
    let mut pe = vec![0f32; (2 * t - 1) * DIM];
    for (k, row) in pe.chunks_exact_mut(DIM).enumerate() {
        let r = (t as f32 - 1.0) - k as f32;
        for i in 0..DIM / 2 {
            let div = (-(10000f32.ln()) / DIM as f32 * (2 * i) as f32).exp();
            row[2 * i] = (r * div).sin();
            row[2 * i + 1] = (r * div).cos();
        }
    }
    Tensor::from_vec(pe, (2 * t - 1, DIM), dev)
}

/// The subsampling by 8: three convolutions of stride 2 over time and frequency, then a linear map to DIM.
struct PreEncode {
    conv0: (Tensor, Tensor),
    conv2: (Tensor, Tensor),
    conv3: (Tensor, Tensor),
    conv5: (Tensor, Tensor),
    conv6: (Tensor, Tensor),
    out: QMatMul,
    out_bias: Tensor,
}

impl PreEncode {
    fn load(f: &File, dev: &Device) -> candle_core::Result<Self> {
        let conv = |i: usize| -> candle_core::Result<(Tensor, Tensor)> {
            Ok((f.int8(&format!("pre_encode.conv.{i}.weight"), dev)?, f.float(&format!("pre_encode.conv.{i}.bias"), dev)?))
        };
        Ok(Self {
            conv0: conv(0)?,
            conv2: conv(2)?,
            conv3: conv(3)?,
            conv5: conv(5)?,
            conv6: conv(6)?,
            out: f.linear("pre_encode.out.weight", dev)?,
            out_bias: f.float("pre_encode.out.bias", dev)?,
        })
    }

    /// features [BANDS, frames] -> [frames / 8, DIM]
    fn forward(&self, x: &Tensor) -> candle_core::Result<Tensor> {
        let conv = |x: &Tensor, (w, b): &(Tensor, Tensor), stride: usize, groups: usize| {
            let pad = w.dim(3)? / 2;
            x.conv2d(w, pad, stride, 1, groups)?.broadcast_add(&b.reshape((1, CHANNELS, 1, 1))?)
        };
        let x = x.t()?.unsqueeze(0)?.unsqueeze(0)?.contiguous()?; // [1, 1, frames, BANDS]
        let x = conv(&x, &self.conv0, 2, 1)?.relu()?;
        let x = conv(&conv(&x, &self.conv2, 2, CHANNELS)?, &self.conv3, 1, 1)?.relu()?;
        let x = conv(&conv(&x, &self.conv5, 2, CHANNELS)?, &self.conv6, 1, 1)?.relu()?;
        let (_, c, t, f) = x.dims4()?;
        let x = x.squeeze(0)?.transpose(0, 1)?.reshape((t, c * f))?;
        self.out.forward(&x)?.broadcast_add(&self.out_bias)
    }
}

/// The blocks are units of their own: `keep(k)` holds the first k loaded, and a phrase reads the others from the
/// file as it reaches them and lets them go after, so that only k blocks stay in memory between phrases. The file
/// is open only while blocks are read.
pub struct Encoder {
    path: std::path::PathBuf,
    pre: PreEncode,
    layers: Vec<Option<Layer>>,
    device: Device,
    _last: card::GiveBack,
}

impl Drop for Encoder {
    fn drop(&mut self) {
        let _ = card::bind(&self.device);
    }
}

/// The encoder's output: [DIM, len], one column a frame of 80 ms.
pub struct Encoded {
    pub data: Vec<f32>,
    pub len: usize,
}

/// The bytes of each block in the file (the prepared one when it is there): what holding it costs.
pub fn block_bytes(file: &Path) -> Result<Vec<u64>, String> {
    let f = File::open(file)?;
    Ok((0..LAYERS)
        .map(|i| {
            let prefix = format!("layers.{i}.");
            f.index.iter().filter(|(n, _)| n.starts_with(&prefix)).map(|(_, e)| e.3 as u64).sum()
        })
        .collect())
}

/// The frames of the audio after the subsampling: (L + 2 - 3) / 2 + 1, three times, as the graph counts them.
fn subsampled(len: usize) -> usize {
    (0..3).fold(len as f64, |l, _| ((l - 1.0) / 2.0 + 1.0).floor()) as usize
}

impl Encoder {
    /// All the blocks loaded.
    pub fn load(file: &Path, device: &Device) -> Result<Self, String> {
        Self::read(&File::open(file)?, file, device)
    }

    /// The Q8_0 file beside the int8 one, offline (see File).
    pub fn prepare(file: &Path) -> Result<(), String> {
        let f = File::open(file)?;
        Self::read(&f, file, &Device::Cpu)?;
        f.write_prepared(file)
    }

    fn read(f: &File, path: &Path, device: &Device) -> Result<Self, String> {
        let pre = PreEncode::load(f, device).map_err(err)?;
        let mut me = Self { path: path.into(), pre, layers: (0..LAYERS).map(|_| None).collect(), device: device.clone(), _last: card::GiveBack(device.clone()) };
        me.keep_from(Some(f), |_| true)?;
        Ok(me)
    }

    /// The first k blocks loaded, the others let go.
    pub fn keep(&mut self, k: usize) -> Result<(), String> {
        self.keep_from(None, |i| i < k)
    }

    /// Block i loaded, the others as they are (a unit of the scheduler of its own).
    pub fn hold(&mut self, i: usize) -> Result<(), String> {
        let held: Vec<bool> = self.layers.iter().map(Option::is_some).collect();
        self.keep_from(None, |j| j == i || held[j])
    }

    /// Block i let go, the others as they are.
    pub fn let_go(&mut self, i: usize) -> Result<(), String> {
        let held: Vec<bool> = self.layers.iter().map(Option::is_some).collect();
        self.keep_from(None, |j| j != i && held[j])
    }

    fn keep_from(&mut self, open: Option<&File>, keep: impl Fn(usize) -> bool) -> Result<(), String> {
        card::bind(&self.device)?;
        let wanted = (0..LAYERS).any(|i| keep(i) && self.layers[i].is_none());
        let mapped = if open.is_none() && wanted { Some(File::open(&self.path)?) } else { None };
        let f = open.or(mapped.as_ref());
        for i in 0..LAYERS {
            match (keep(i), self.layers[i].is_some(), f) {
                (true, false, Some(f)) => self.layers[i] = Some(Layer::load(f, i, &self.device).map_err(err)?),
                (false, true, _) => self.layers[i] = None,
                _ => {}
            }
        }
        card::give_back(&self.device)
    }

    /// How many blocks are loaded.
    pub fn resident(&self) -> usize {
        self.layers.iter().filter(|l| l.is_some()).count()
    }

    /// The blocks not held are read on other threads, AHEAD at a time, while the ones before them compute (the
    /// first while the subsampling does), and let go once they have computed.
    pub fn forward(&self, f: &Features) -> Result<Encoded, String> {
        let missing: Vec<usize> = (0..LAYERS).filter(|&i| self.layers[i].is_none()).collect();
        let file = if missing.is_empty() { None } else { Some(File::open(&self.path)?) };
        std::thread::scope(|scope| -> candle_core::Result<Encoded> {
            // on the processor a reader makes the whole block; on the card it only reads the bytes and this thread
            // places them, as two threads placing on candle's one stream at once hung it
            let read = |i: usize| {
                let (file, device) = (file.as_ref().expect("open when a block is missing"), &self.device);
                std::thread::Builder::new().spawn_scoped(scope, move || -> candle_core::Result<Ahead> {
                    Ok(if device.is_cpu() {
                        Ahead::Made(Layer::load(file, i, device)?)
                    } else {
                        Ahead::Read(file.stage(&format!("layers.{i}.")).map_err(candle_core::Error::msg)?)
                    })
                })
            };
            let mut ahead = std::collections::VecDeque::new();
            for &i in missing.iter().take(AHEAD) {
                ahead.push_back(read(i)?);
            }
            let mut queued = missing.iter().skip(AHEAD);
            let x = Tensor::from_slice(&f.data, (BANDS, f.frames), &self.device)?;
            let x = self.pre.forward(&x)?;
            // the frames past the audio's end reach nothing of the others: attention masks them, the convolution
            // sees zeros there; so they are dropped here
            let len = subsampled(f.len).min(x.dim(0)?);
            let mut x = x.narrow(0, 0, len)?;
            let pos = positions(len, &self.device)?;
            for (i, l) in self.layers.iter().enumerate() {
                let read_now;
                let l = match l {
                    Some(l) => l,
                    None => {
                        read_now = match ahead.pop_front().expect("read ahead").join().map_err(|_| candle_core::Error::msg("the reader stopped"))?? {
                            Ahead::Made(l) => l,
                            Ahead::Read(f) => Layer::load(&f, i, &self.device)?,
                        };
                        if let Some(&m) = queued.next() {
                            ahead.push_back(read(m)?);
                        }
                        &read_now
                    }
                };
                x = l.forward(&x, &pos)?;
            }
            if !missing.is_empty() {
                x = x.contiguous()?;
                card::give_back(&self.device).map_err(candle_core::Error::msg)?;
            }
            Ok(Encoded { data: x.t()?.flatten_all()?.to_vec1()?, len })
        })
        .map_err(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> std::path::PathBuf {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../voice/models/parakeet-tdt-0.6b-v3-int8")
    }

    fn wav(p: &Path) -> Vec<f32> {
        let b = std::fs::read(p).unwrap();
        let at = b.windows(4).position(|w| w == b"data").unwrap() + 8;
        b[at..].chunks_exact(2).map(|x| f32::from(i16::from_le_bytes([x[0], x[1]])) / 32768.0).collect()
    }

    /// The reference: the int8 encoder over DequantizeLinear (what OpenVINO runs) under onnxruntime, [DIM, len].
    fn onnx(m: &Path, f: &Features) -> (Vec<f32>, usize) {
        let mut s = ort::session::Session::builder().unwrap().commit_from_file(crate::encoder_file(m).unwrap()).unwrap();
        let x = ndarray::Array3::from_shape_vec((1, crate::mel::BANDS, f.frames), f.data.clone()).unwrap();
        let out = s
            .run(ort::inputs![
                "audio_signal" => ort::value::Tensor::from_array(x).unwrap(),
                "length" => ort::value::Tensor::from_array(ndarray::Array1::from_vec(vec![f.len as i64])).unwrap(),
            ])
            .unwrap();
        let y = out["outputs"].try_extract_array::<f32>().unwrap();
        let len = out["encoded_lengths"].try_extract_array::<i64>().unwrap()[0] as usize;
        let t = y.shape()[2];
        let y: Vec<f32> = y.iter().copied().collect();
        ((0..DIM).flat_map(|c| y[c * t..c * t + len].to_vec()).collect(), len)
    }

    /// Each frame of the candle encoder points where onnxruntime's does: cosine at least 0.99 on a recording of mine.
    #[test]
    #[ignore = "loads the 650 MB model twice"]
    fn the_encoder_gives_what_onnx_gives() {
        let (m, take) = (model(), model().join("../../bench/takes/01.wav"));
        if !m.join("encoder.safetensors").exists() || !take.exists() {
            return;
        }
        let f = crate::mel::Mel::load(&m.join("features.safetensors")).unwrap().features(&wav(&take));
        let (want, len) = onnx(&m, &f);
        let got = Encoder::load(&m.join("encoder.safetensors"), &Device::Cpu).unwrap().forward(&f).unwrap();
        assert_eq!(got.len, len);
        let col = |v: &[f32], t: usize| (0..DIM).map(|c| v[c * len + t]).collect::<Vec<f32>>();
        let worst = (0..len)
            .map(|t| {
                let (a, b) = (col(&want, t), col(&got.data, t));
                let dot: f32 = a.iter().zip(&b).map(|(x, y)| x * y).sum();
                dot / (a.iter().map(|x| x * x).sum::<f32>().sqrt() * b.iter().map(|x| x * x).sum::<f32>().sqrt())
            })
            .fold(1f32, f32::min);
        eprintln!("the worst frame's cosine: {worst}");
        assert!(worst > 0.99, "the worst frame's cosine is {worst}");
    }

    /// Where the encoder's time goes on a long phrase (TUTOR_TAKE: another wav), on the processor.
    /// cargo test -p asr --release profile_of_the_encoder -- --ignored --nocapture
    #[test]
    #[ignore = "loads the 650 MB model"]
    fn profile_of_the_encoder() {
        let m = model();
        let take = std::env::var_os("TUTOR_TAKE").map(std::path::PathBuf::from).unwrap_or(m.join("../../test-audio/2026-11-19/p4.wav"));
        let f = crate::mel::Mel::load(&m.join("features.safetensors")).unwrap().features(&wav(&take));
        let e = Encoder::load(&m.join("encoder.safetensors"), &Device::Cpu).unwrap();
        e.forward(&f).unwrap();
        let clock = std::time::Instant::now;
        let t0 = clock();
        let x = e.pre.forward(&Tensor::from_slice(&f.data, (BANDS, f.frames), &Device::Cpu).unwrap()).unwrap();
        let pre = t0.elapsed().as_secs_f64();
        let len = subsampled(f.len).min(x.dim(0).unwrap());
        let mut x = x.narrow(0, 0, len).unwrap();
        let pos = positions(len, &Device::Cpu).unwrap();
        let (mut ff, mut att, mut conv) = (0.0, 0.0, 0.0);
        for l in e.layers.iter().flatten() {
            let t = clock();
            let h = (&x + (l.ff1.forward(&l.ff1_norm.forward(&x).unwrap()).unwrap() * 0.5).unwrap()).unwrap();
            ff += t.elapsed().as_secs_f64();
            let t = clock();
            let h = (&h + l.attention(&l.att_norm.forward(&h).unwrap(), &pos).unwrap()).unwrap();
            att += t.elapsed().as_secs_f64();
            let t = clock();
            let h = (&h + l.convolution(&l.conv_norm.forward(&h).unwrap()).unwrap()).unwrap();
            conv += t.elapsed().as_secs_f64();
            let t = clock();
            let h = (&h + (l.ff2.forward(&l.ff2_norm.forward(&h).unwrap()).unwrap() * 0.5).unwrap()).unwrap();
            x = l.out_norm.forward(&h).unwrap();
            ff += t.elapsed().as_secs_f64();
        }
        eprintln!("{} frames -> {len}: pre_encode {pre:.3} s, feed-forward {ff:.3} s, attention {att:.3} s, convolution {conv:.3} s", f.frames);
    }

    /// The parts of one attention on T = 278 frames (random input), 24 times.
    #[test]
    #[ignore = "loads the 650 MB model"]
    fn profile_of_the_attention() {
        let m = model();
        let e = Encoder::load(&m.join("encoder.safetensors"), &Device::Cpu).unwrap();
        let l = e.layers[0].as_ref().unwrap();
        let t = 278;
        let x = Tensor::randn(0f32, 1.0, (t, DIM), &Device::Cpu).unwrap();
        let pos = positions(t, &Device::Cpu).unwrap();
        let clock = std::time::Instant::now;
        let heads = |mm: &QMatMul, x: &Tensor| mm.forward(x).unwrap().reshape((x.dim(0).unwrap(), HEADS, HEAD_DIM)).unwrap().transpose(0, 1).unwrap().contiguous().unwrap();
        let (mut lin, mut scores, mut shift, mut soft, mut av, mut merge, mut out) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        for _ in 0..24 {
            let c = clock();
            let (q, k, v, p) = (heads(&l.q, &x), heads(&l.k, &x), heads(&l.v, &x), heads(&l.pos, &pos));
            lin += c.elapsed().as_secs_f64();
            let c = clock();
            let content = q.broadcast_add(&l.bias_u).unwrap().matmul(&k.t().unwrap()).unwrap();
            let bd = q.broadcast_add(&l.bias_v).unwrap().matmul(&p.t().unwrap()).unwrap();
            scores += c.elapsed().as_secs_f64();
            let c = clock();
            let position = rel_shift(&bd).unwrap();
            shift += c.elapsed().as_secs_f64();
            let c = clock();
            let att = candle_nn::ops::softmax_last_dim(&((content + position).unwrap() / (HEAD_DIM as f64).sqrt()).unwrap()).unwrap();
            soft += c.elapsed().as_secs_f64();
            let c = clock();
            let o = att.matmul(&v).unwrap();
            av += c.elapsed().as_secs_f64();
            let c = clock();
            let o = o.transpose(0, 1).unwrap().reshape((t, DIM)).unwrap();
            merge += c.elapsed().as_secs_f64();
            let c = clock();
            let _ = l.out.forward(&o).unwrap();
            out += c.elapsed().as_secs_f64();
        }
        eprintln!("linear q k v pos {lin:.3} s, scores {scores:.3} s, shift {shift:.3} s, softmax {soft:.3} s, values {av:.3} s, merge {merge:.3} s, out {out:.3} s");
    }


    /// Only the first K blocks stay loaded; the others are read for the phrase and let go: the same output, and
    /// still K blocks loaded after it.
    #[test]
    #[ignore = "loads the 650 MB model"]
    fn the_blocks_past_the_first_k_are_loaded_for_the_phrase_only() {
        let (m, take) = (model(), model().join("../../bench/takes/01.wav"));
        if !m.join("encoder.safetensors").exists() || !take.exists() {
            return;
        }
        let f = crate::mel::Mel::load(&m.join("features.safetensors")).unwrap().features(&wav(&take));
        let file = m.join("encoder.safetensors");
        let all = Encoder::load(&file, &Device::Cpu).unwrap();
        let mut some = Encoder::load(&file, &Device::Cpu).unwrap();
        some.keep(4).unwrap();
        assert_eq!((all.resident(), some.resident()), (LAYERS, 4));
        assert_eq!(all.forward(&f).unwrap().data, some.forward(&f).unwrap().data);
        assert_eq!(some.resident(), 4, "the blocks read for the phrase are let go");
        some.keep(6).unwrap();
        assert_eq!(some.resident(), 6);
    }

    /// On the card: keep(4) gives back the memory of the 20 blocks let go (27 MB each), not only to candle's pool.
    #[cfg(feature = "cuda")]
    #[test]
    #[ignore = "loads the 650 MB model onto the card"]
    fn the_blocks_let_go_give_their_card_memory_back() {
        let m = model();
        let dev = crate::candle_device(true).unwrap();
        let free = || dev.as_cuda_device().unwrap().cuda_stream().context().mem_get_info().unwrap().0;
        let mut e = Encoder::load(&m.join("encoder.safetensors"), &dev).unwrap();
        let before = free();
        e.keep(4).unwrap();
        let after = free();
        eprintln!("free on the card: {} MiB, then {} MiB", before >> 20, after >> 20);
        assert!(after >= before + (20 * 24 << 20), "{} MiB given back", (after as i64 - before as i64) >> 20);
    }

    /// On the card: the scheduler tries blocks in each other's place (loads 8 to 23, each then let go for another).
    /// The 8 held cost their own bytes, and the model let go gives back all of it.
    #[cfg(feature = "cuda")]
    #[test]
    #[ignore = "loads the 650 MB model onto the card"]
    fn blocks_swapped_and_the_model_let_go_leave_no_card_memory_taken() {
        let dev = crate::candle_device(true).unwrap();
        let free = || dev.as_cuda_device().unwrap().cuda_stream().context().mem_get_info().unwrap().0 as i64 >> 20;
        let start = free();
        let mut e = Encoder::load(&model().join("encoder.safetensors"), &dev).unwrap();
        e.keep(0).unwrap();
        let none = free();
        (0..8).for_each(|i| e.hold(i).unwrap());
        let eight = free();
        // as the scheduler does: two threads load, a third lets go and at the end drops the model
        let shared = std::sync::Mutex::new(Some(e));
        for i in 8..LAYERS {
            let on = |f: &(dyn Fn(&mut Encoder) + Sync)| std::thread::scope(|s| drop(s.spawn(|| f(shared.lock().unwrap().as_mut().unwrap())).join().unwrap()));
            on(&|e| e.hold(i).unwrap());
            on(&|e| e.let_go(i - 8).unwrap());
        }
        let swapped = free();
        std::thread::scope(|s| drop(s.spawn(|| drop(shared.lock().unwrap().take())).join().unwrap()));
        let end = free();
        eprintln!("MiB taken: no blocks {}, 8 held {}, 8 after the swaps {}, let go {}", start - none, start - eight, start - swapped, start - end);
        assert!(eight - swapped <= 64, "the swaps left {} MiB", eight - swapped);
        assert!(start - end <= 32, "the model let go left {} MiB", start - end);
    }

    /// The weights file stays mapped only while blocks are read: after a load its pages leave the process, so it
    /// grows by the matrices it holds, not by them and the file again.
    #[cfg(windows)]
    #[test]
    #[ignore = "loads the 650 MB model"]
    fn the_weights_file_leaves_the_process_after_loading() {
        use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        let ram = || {
            let mut c: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
            c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
            // SAFETY: the counters are this process's own, the size is the struct's
            unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
            c.WorkingSetSize
        };
        let file = model().join("encoder.q8_0.safetensors");
        let size = std::fs::metadata(&file).unwrap().len() as usize;
        let before = ram();
        let e = Encoder::load(&model().join("encoder.safetensors"), &Device::Cpu).unwrap();
        let grown = ram() - before;
        eprintln!("the file {} MB, the process grew by {} MB", size >> 20, grown >> 20);
        assert!(grown < size * 3 / 2, "grew by {} MB", grown >> 20);
        drop(e);
    }

    /// With no block kept, a phrase reads the next blocks while the current one computes: a block not kept costs the
    /// phrase at most 10 ms on the card (TUTOR_CUDA=1), its upload, and 12 ms on the processor, where the readers
    /// share the cores with the computing (23 ms before it read ahead). That is the price the planner weighs against
    /// the block's memory, 24 MiB.
    #[test]
    #[ignore = "loads the 650 MB model"]
    fn reading_the_blocks_hides_behind_the_computing() {
        let m = model();
        let take = m.join("../../bench/takes/01.wav");
        let dev = crate::candle_device(std::env::var_os("TUTOR_CUDA").is_some()).unwrap();
        let f = crate::mel::Mel::load(&m.join("features.safetensors")).unwrap().features(&wav(&take));
        let mut e = Encoder::load(&m.join("encoder.safetensors"), &dev).unwrap();
        let time = |e: &Encoder| {
            e.forward(&f).unwrap();
            let t = std::time::Instant::now();
            for _ in 0..3 {
                e.forward(&f).unwrap();
            }
            t.elapsed().as_secs_f64() / 3.0
        };
        let all = time(&e);
        e.keep(0).unwrap();
        let none = time(&e);
        let each = (none - all) / LAYERS as f64;
        eprintln!("every block kept {all:.3} s, none {none:.3} s, {:.1} ms a block", each * 1e3);
        let most = if dev.is_cpu() { 0.012 } else { 0.010 };
        assert!(each < most, "{:.1} ms a block", each * 1e3);
    }

    /// A block reads as fast from a file just opened as from one read before: the weights are read, not mapped,
    /// so no page of them is faulted in (a mapping faulted 6400 pages a block, 13.6 ms against 7.1 warm).
    #[test]
    #[ignore = "reads the 650 MB model"]
    fn a_block_reads_as_fast_from_a_file_just_opened() {
        let file = model().join("encoder.safetensors");
        let dev = crate::candle_device(std::env::var_os("TUTOR_CUDA").is_some()).unwrap();
        let kept = File::open(&file).unwrap();
        let each = |fresh: bool| {
            let t = std::time::Instant::now();
            for i in 0..LAYERS {
                let opened = if fresh { Some(File::open(&file).unwrap()) } else { None };
                drop(Layer::load(opened.as_ref().unwrap_or(&kept), i, &dev).unwrap());
            }
            t.elapsed().as_secs_f64() / LAYERS as f64
        };
        each(false);
        let warm = each(false);
        let opened = each(true);
        eprintln!("a block: from a file just opened {:.1} ms, from one read before {:.1} ms", opened * 1e3, warm * 1e3);
        assert!(opened < warm * 1.3, "{:.2} times", opened / warm);
    }

    /// One block at a time: hold(i) loads block i alone, let_go(i) drops it, and a phrase gives the same output.
    #[test]
    #[ignore = "loads the 650 MB model"]
    fn one_block_is_held_and_let_go_on_its_own() {
        let m = model();
        let take = m.join("../../bench/takes/01.wav");
        let f = crate::mel::Mel::load(&m.join("features.safetensors")).unwrap().features(&wav(&take));
        let mut e = Encoder::load(&m.join("encoder.safetensors"), &Device::Cpu).unwrap();
        let all = e.forward(&f).unwrap().data;
        e.keep(0).unwrap();
        e.hold(5).unwrap();
        assert_eq!(e.resident(), 1);
        assert_eq!(e.forward(&f).unwrap().data, all);
        e.let_go(5).unwrap();
        assert_eq!(e.resident(), 0);
        let sizes = block_bytes(&m.join("encoder.safetensors")).unwrap();
        assert_eq!(sizes.len(), LAYERS);
        assert!(sizes.iter().all(|&b| b > 20 << 20 && b < 30 << 20), "{sizes:?}");
    }
}
