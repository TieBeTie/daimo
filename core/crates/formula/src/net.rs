//! Texo (FormulaNet) on candle: an HGNetv2 encoder of convolutions and a two-layer MBart decoder, from the published
//! model.safetensors. A convolution is a product of matrices (im2col, then cuBLAS or gemm): candle's own kernel on the
//! card takes a grouped one channel by channel. A batch norm is folded into its convolution at the load.
use candle_core::{DType, Device, Result, Tensor, D};

use std::collections::HashMap;
use std::path::Path;

type W = HashMap<String, Tensor>;

/// A window over x: for each place of the kernel the pixels it meets, as one pick of the padded plane.
struct Conv {
    w: Tensor,
    b: Tensor,
    k: usize,
    stride: usize,
    depthwise: bool,
    relu: bool,
    picks: std::sync::Mutex<Option<((usize, usize), Tensor)>>,
}

impl Conv {
    fn new(w: &W, name: &str, stride: usize, depthwise: bool, relu: bool, dev: &Device) -> Result<Self> {
        let t = |n: &str| {
            w.get(&format!("{name}.{n}")).ok_or_else(|| candle_core::Error::msg(format!("no tensor {name}.{n}")))
        };
        let (out, inp, k, _) = t("conv.weight")?.dims4()?;
        let scale = (t("bn.weight")? / (t("bn.running_var")? + 1e-5)?.sqrt()?)?;
        let b = (t("bn.bias")? - (t("bn.running_mean")? * &scale)?)?;
        let m = t("conv.weight")?.broadcast_mul(&scale.reshape((out, 1, 1, 1))?)?;
        let m = if depthwise { m.reshape((out, 1, k * k))? } else { m.reshape((out, inp * k * k))? };
        Ok(Self {
            w: m.to_device(dev)?,
            b: b.reshape((out, 1))?.to_device(dev)?,
            k,
            stride,
            depthwise,
            relu,
            picks: Default::default(),
        })
    }

    /// x [C, H, W]
    fn forward(&self, x: &Tensor) -> Result<Tensor> {
        let (c, h0, w0) = x.dims3()?;
        let (k, pad) = (self.k, (self.k - 1) / 2);
        let (h, w) = ((h0 + 2 * pad - k) / self.stride + 1, (w0 + 2 * pad - k) / self.stride + 1);
        let flat = x.reshape((c, h0 * w0))?;
        let y = if k == 1 {
            self.w.matmul(&flat)?
        } else {
            let mut picks = self.picks.lock().unwrap();
            if picks.as_ref().is_none_or(|(size, _)| *size != (h0, w0)) {
                // a place outside the plane takes the zero put after it
                let mut at = Vec::with_capacity(k * k * h * w);
                for p in 0..k * k {
                    for i in 0..h {
                        for j in 0..w {
                            let (r, q) = (i * self.stride + p / k, j * self.stride + p % k);
                            let inside = (pad..h0 + pad).contains(&r) && (pad..w0 + pad).contains(&q);
                            at.push(if inside { ((r - pad) * w0 + q - pad) as u32 } else { (h0 * w0) as u32 });
                        }
                    }
                }
                *picks = Some(((h0, w0), Tensor::from_vec(at, k * k * h * w, x.device())?));
            }
            let flat = flat.pad_with_zeros(1, 0, 1)?;
            let cols = flat.index_select(&picks.as_ref().expect("made above").1, 1)?;
            if self.depthwise {
                self.w.matmul(&cols.reshape((c, k * k, h * w))?)?.reshape((c, h * w))?
            } else {
                self.w.matmul(&cols.reshape((c * k * k, h * w))?)?
            }
        };
        let y = y.broadcast_add(&self.b)?;
        let y = if self.relu { y.relu()? } else { y };
        y.reshape(((), h, w))
    }
}

struct Block {
    layers: Vec<Vec<Conv>>,
    squeeze: Conv,
    excite: Conv,
    residual: bool,
}
struct Stage {
    down: Option<Conv>,
    blocks: Vec<Block>,
}
pub struct Encoder {
    stem: [Conv; 5],
    stages: Vec<Stage>,
}

impl Encoder {
    fn new(w: &W, dev: &Device) -> Result<Self> {
        let s = |n: &str, stride| Conv::new(w, &format!("encoder.stem.{n}"), stride, false, true, dev);
        let stages = [(1, false, false), (1, true, false), (3, true, true), (1, true, true)]
            .into_iter()
            .enumerate()
            .map(|(i, (n, down, light))| {
                let p = format!("encoder.stages.{i}");
                let blocks = (0..n)
                    .map(|b| {
                        let p = format!("{p}.blocks.{b}");
                        let layers = (0..6)
                            .map(|l| {
                                let p = format!("{p}.layers.{l}");
                                if light {
                                    Ok(vec![
                                        Conv::new(w, &format!("{p}.conv1"), 1, false, false, dev)?,
                                        Conv::new(w, &format!("{p}.conv2"), 1, true, true, dev)?,
                                    ])
                                } else {
                                    Ok(vec![Conv::new(w, &p, 1, false, true, dev)?])
                                }
                            })
                            .collect::<Result<_>>()?;
                        let one = |n: &str| Conv::new(w, &format!("{p}.aggregation_{n}_conv"), 1, false, true, dev);
                        Ok(Block { layers, squeeze: one("squeeze")?, excite: one("excitation")?, residual: b > 0 })
                    })
                    .collect::<Result<_>>()?;
                Ok(Stage {
                    down: if down {
                        Some(Conv::new(w, &format!("{p}.downsample"), 2, true, false, dev)?)
                    } else {
                        None
                    },
                    blocks,
                })
            })
            .collect::<Result<_>>()?;
        Ok(Self { stem: [s("stem1", 2)?, s("stem2a", 1)?, s("stem2b", 1)?, s("stem3", 2)?, s("stem4", 1)?], stages })
    }

    /// pixels [3, H, W] to [H/32 * W/32, 2048]
    pub fn forward(&self, x: &Tensor) -> Result<Tensor> {
        let pad = |x: &Tensor| x.pad_with_zeros(1, 0, 1)?.pad_with_zeros(2, 0, 1);
        let [a, b, c, d, e] = &self.stem;
        let x = pad(&a.forward(x)?)?;
        let x2 = c.forward(&pad(&b.forward(&x)?)?)?;
        // max over 2 by 2, stride 1
        let (h, w) = (x.dim(1)? - 1, x.dim(2)? - 1);
        let r = x.narrow(2, 0, w)?.maximum(&x.narrow(2, 1, w)?)?;
        let x1 = r.narrow(1, 0, h)?.maximum(&r.narrow(1, 1, h)?)?;
        let mut x = e.forward(&d.forward(&Tensor::cat(&[&x1, &x2], 0)?)?)?;
        for s in &self.stages {
            if let Some(d) = &s.down {
                x = d.forward(&x)?;
            }
            for b in &s.blocks {
                let mut all = vec![x.clone()];
                for l in &b.layers {
                    let mut y = all[all.len() - 1].clone();
                    for c in l {
                        y = c.forward(&y)?;
                    }
                    all.push(y);
                }
                let y = b.excite.forward(&b.squeeze.forward(&Tensor::cat(&all, 0)?)?)?;
                x = if b.residual { (y + &x)? } else { y };
            }
        }
        x.flatten_from(1)?.t()?.contiguous()
    }
}

struct Lin(Tensor, Option<Tensor>);
impl Lin {
    fn f(&self, x: &Tensor) -> Result<Tensor> {
        let y = x.matmul(&self.0)?;
        match &self.1 {
            Some(b) => y.broadcast_add(b),
            None => Ok(y),
        }
    }
}
struct Ln(Tensor, Tensor);
impl Ln {
    fn f(&self, x: &Tensor) -> Result<Tensor> {
        let x = x.broadcast_sub(&x.mean_keepdim(D::Minus1)?)?;
        let v = x.sqr()?.mean_keepdim(D::Minus1)?;
        x.broadcast_div(&(v + 1e-5)?.sqrt()?)?.broadcast_mul(&self.0)?.broadcast_add(&self.1)
    }
}
struct Attn {
    q: Lin,
    k: Lin,
    v: Lin,
    o: Lin,
}
struct Layer {
    own: Attn,
    n1: Ln,
    cross: Attn,
    n2: Ln,
    f1: Lin,
    f2: Lin,
    n3: Ln,
}
pub struct Decoder {
    proj: Lin,
    tok: Tensor,
    pos: Tensor,
    ln0: Ln,
    layers: Vec<Layer>,
    ln: Ln,
    head: Lin,
    heads: usize,
}
type Kv = (Tensor, Tensor);
pub struct State {
    own: Vec<Option<Kv>>,
    cross: Vec<Kv>,
    at: usize,
}

impl Attn {
    fn kv(&self, x: &Tensor, heads: usize) -> Result<Kv> {
        Ok((split(&self.k.f(x)?, heads)?, split(&self.v.f(x)?, heads)?))
    }
    fn f(&self, x: &Tensor, (k, v): &Kv, heads: usize) -> Result<Tensor> {
        let q = split(&self.q.f(x)?, heads)?;
        let a = candle_nn::ops::softmax(&(q.matmul(&k.t()?)? * (1.0 / (q.dim(2)? as f64).sqrt()))?, D::Minus1)?;
        self.o.f(&a.matmul(v)?.transpose(0, 1)?.flatten_from(1)?)
    }
}
fn split(x: &Tensor, heads: usize) -> Result<Tensor> {
    let (n, d) = x.dims2()?;
    x.reshape((n, heads, d / heads))?.transpose(0, 1)?.contiguous()
}

impl Decoder {
    fn new(w: &W, heads: usize, dev: &Device) -> Result<Self> {
        let g = |n: String| w.get(&n).ok_or_else(|| candle_core::Error::msg(format!("no tensor {n}")))?.to_device(dev);
        let lin = |n: &str, b: bool| -> Result<Lin> {
            Ok(Lin(g(format!("{n}.weight"))?.t()?.contiguous()?, if b { Some(g(format!("{n}.bias"))?) } else { None }))
        };
        let ln = |n: &str| -> Result<Ln> { Ok(Ln(g(format!("{n}.weight"))?, g(format!("{n}.bias"))?)) };
        let d = "decoder.model.decoder";
        let layers = (0..2)
            .map(|i| {
                let p = format!("{d}.layers.{i}");
                let a = |n: &str| -> Result<Attn> {
                    let l = |x: &str| lin(&format!("{p}.{n}.{x}_proj"), true);
                    Ok(Attn { q: l("q")?, k: l("k")?, v: l("v")?, o: l("out")? })
                };
                Ok(Layer {
                    own: a("self_attn")?,
                    n1: ln(&format!("{p}.self_attn_layer_norm"))?,
                    cross: a("encoder_attn")?,
                    n2: ln(&format!("{p}.encoder_attn_layer_norm"))?,
                    f1: lin(&format!("{p}.fc1"), true)?,
                    f2: lin(&format!("{p}.fc2"), true)?,
                    n3: ln(&format!("{p}.final_layer_norm"))?,
                })
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            proj: lin("enc_to_dec_proj", true)?,
            tok: g(format!("{d}.embed_tokens.weight"))?,
            pos: g(format!("{d}.embed_positions.weight"))?,
            ln0: ln(&format!("{d}.layernorm_embedding"))?,
            layers,
            ln: ln(&format!("{d}.layer_norm"))?,
            head: lin("decoder.lm_head", false)?,
            heads,
        })
    }
    pub fn start(&self, hidden: &Tensor) -> Result<State> {
        let h = self.proj.f(hidden)?;
        Ok(State {
            own: self.layers.iter().map(|_| None).collect(),
            cross: self.layers.iter().map(|l| l.cross.kv(&h, self.heads)).collect::<Result<_>>()?,
            at: 0,
        })
    }
    /// One token in, the most likely next one out.
    pub fn step(&self, s: &mut State, token: i64) -> Result<i64> {
        // MBart: the embedding scaled by the root of its width, positions from 2
        let x = (self.tok.narrow(0, token as usize, 1)? * (self.tok.dim(1)? as f64).sqrt())?;
        let mut x = self.ln0.f(&(x + self.pos.narrow(0, s.at + 2, 1)?)?)?;
        for (i, l) in self.layers.iter().enumerate() {
            let h = l.n1.f(&x)?;
            let (mut k, mut v) = l.own.kv(&h, self.heads)?;
            if let Some((pk, pv)) = &s.own[i] {
                k = Tensor::cat(&[pk, &k], 1)?;
                v = Tensor::cat(&[pv, &v], 1)?;
            }
            let kv = (k, v);
            x = (x + l.own.f(&h, &kv, self.heads)?)?;
            s.own[i] = Some(kv);
            x = (&x + l.cross.f(&l.n2.f(&x)?, &s.cross[i], self.heads)?)?;
            x = (&x + l.f2.f(&l.f1.f(&l.n3.f(&x)?)?.gelu_erf()?)?)?;
        }
        s.at += 1;
        Ok(self.head.f(&self.ln.f(&x)?)?.squeeze(0)?.argmax(0)?.to_dtype(DType::U32)?.to_scalar::<u32>()? as i64)
    }
}
/// The encoder on `dev`; the decoder on `dec`: it takes a token at a time, work too small for the card (2 ms a token
/// there, 1.1 ms on the processor).
pub fn load(file: &Path, heads: usize, dev: &Device, dec: &Device) -> Result<(Encoder, Decoder)> {
    let w = candle_core::safetensors::load(file, &Device::Cpu)?;
    Ok((Encoder::new(&w, dev)?, Decoder::new(&w, heads, dec)?))
}
