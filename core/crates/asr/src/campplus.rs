//! CAM++ (3D-Speaker), the network of the voice print, from its safetensors (requant's onnx-weights): a small ResNet
//! over the spectrum, then 52 densely connected layers along time, each masked by its context, then the mean and the
//! deviation over time. The arithmetic is candle's own matrix kernel (gemm) on plain memory: a tap of a convolution
//! is a shifted view of the rows, so nothing is copied out per convolution.

use std::collections::HashMap;
use std::path::Path;

use candle_core::{Device, Result, Tensor};
use rayon::prelude::*;

type W = HashMap<String, Tensor>;

fn get<'a>(w: &'a W, name: &str) -> Result<&'a Tensor> {
    w.get(name).ok_or_else(|| candle_core::Error::Msg(format!("no weight {name}")))
}

/// out[rows][t] (+)= w[rows][n] * x[n][t]; the rows of x are `xs` apart, those of out `os`: candle's own kernel on
/// memory that stays ours between the calls
fn mul(w: &[f32], rows: usize, x: &[f32], xs: usize, t: usize, out: &mut [f32], os: usize, more: bool) {
    let n = w.len() / rows;
    assert!(x.len() >= (n - 1) * xs + t && out.len() >= (rows - 1) * os + t);
    unsafe {
        gemm::gemm(
            rows,
            t,
            n,
            out.as_mut_ptr(),
            1,
            os as isize,
            more,
            w.as_ptr(),
            1,
            n as isize,
            x.as_ptr(),
            1,
            xs as isize,
            1.0,
            1.0,
            false,
            false,
            false,
            if rows * n * t > 1_000_000 && rayon::current_thread_index().is_none() {
                gemm::Parallelism::Rayon(0)
            } else {
                gemm::Parallelism::None
            },
        )
    }
}

/// the taps along time apart, each [cout][k * cin] over the frequencies and the channels
struct Conv2 {
    taps: Vec<Vec<f32>>,
    b: Vec<f32>,
    k: usize,
    stride: usize,
    cin: usize,
    cout: usize,
}
/// [f + 2][c][t + 2] with a ring of zeros: a tap is a shifted view, no copies
struct Plane {
    v: Vec<f32>,
    c: usize,
    f: usize,
    t: usize,
}

impl Conv2 {
    fn new(w: &W, name: &str, stride: usize) -> Result<Self> {
        let t = get(w, &format!("{name}.weight"))?;
        let (cout, cin, k, _) = t.dims4()?;
        let taps = (0..k)
            .map(|kt| t.narrow(3, kt, 1)?.squeeze(3)?.transpose(1, 2)?.contiguous()?.flatten_all()?.to_vec1())
            .collect::<Result<_>>()?;
        Ok(Self { taps, b: get(w, &format!("{name}.bias"))?.to_vec1()?, k, stride, cin, cout })
    }
    fn forward(&self, x: &Plane, relu: bool) -> Plane {
        let (s, side) = (x.t + 2, 1 - self.k / 2);
        let nf = (x.f + 2 * (self.k / 2) - self.k) / self.stride + 1;
        let row = self.cout * s;
        let mut v = vec![0.0f32; (nf + 2) * row];
        v[row..(nf + 1) * row].par_chunks_exact_mut(row).enumerate().for_each(|(of, out)| {
            let from = &x.v[(of * self.stride + side) * self.cin * s..][..self.k * self.cin * s];
            for (kt, w) in self.taps.iter().enumerate() {
                mul(w, self.cout, &from[side + kt..], s, x.t, &mut out[1..], s, kt > 0);
            }
            for (o, b) in out.chunks_exact_mut(s).zip(&self.b) {
                let o = &mut o[1..s - 1];
                if relu {
                    o.iter_mut().for_each(|o| *o = (*o + b).max(0.0))
                } else {
                    o.iter_mut().for_each(|o| *o += b)
                }
            }
        });
        Plane { v, c: self.cout, f: nf, t: x.t }
    }
}
fn add_relu(mut a: Plane, b: &Plane) -> Plane {
    a.v.iter_mut().zip(&b.v).for_each(|(x, y)| *x = (*x + y).max(0.0));
    a
}

/// y = relu(x * mul + plus), the batch norm of inference
struct Norm {
    mul: Vec<f32>,
    plus: Vec<f32>,
}
impl Norm {
    fn new(w: &W, n: &str) -> Result<Self> {
        let g = |s: &str| w.get(&format!("{n}.{s}")).map(|t| t.to_vec1::<f32>()).transpose();
        let (m, v) = (g("running_mean")?.unwrap(), g("running_var")?.unwrap());
        let (a, b) = (g("weight")?.unwrap_or(vec![1.0; m.len()]), g("bias")?.unwrap_or(vec![0.0; m.len()]));
        let mul: Vec<f32> = a.iter().zip(&v).map(|(a, v)| a / (v + 1e-5).sqrt()).collect();
        let plus = (0..m.len()).map(|i| b[i] - m[i] * mul[i]).collect();
        Ok(Self { mul, plus })
    }
    fn relu(&self, x: &[f32], t: usize) -> Vec<f32> {
        let mut o = vec![0.0f32; self.mul.len() * t];
        for (c, (o, x)) in o.chunks_exact_mut(t).zip(x.chunks_exact(t)).enumerate() {
            let (m, p) = (self.mul[c], self.plus[c]);
            for (o, x) in o.iter_mut().zip(x) {
                *o = (x * m + p).max(0.0);
            }
        }
        o
    }
}
struct Lin {
    w: Vec<f32>,
    rows: usize,
    b: Option<Vec<f32>>,
}
impl Lin {
    fn new(w: &W, n: &str) -> Result<Self> {
        let t = get(w, &format!("{n}.weight"))?;
        Ok(Self {
            w: t.flatten_all()?.to_vec1()?,
            rows: t.dim(0)?,
            b: w.get(&format!("{n}.bias")).map(|b| b.to_vec1()).transpose()?,
        })
    }
    fn on(&self, x: &[f32], t: usize) -> Vec<f32> {
        let mut y = vec![0.0f32; self.rows * t];
        mul(&self.w, self.rows, x, t, t, &mut y, t, false);
        if let Some(b) = &self.b {
            for (y, b) in y.chunks_exact_mut(t).zip(b) {
                y.iter_mut().for_each(|y| *y += b)
            }
        }
        y
    }
}
struct Dense {
    norm: Norm,
    down: Lin,
    local: Vec<Vec<f32>>,
    c1: Lin,
    c2: Lin,
    dil: usize,
}
impl Dense {
    fn on(&self, x: &[f32], t: usize) -> Vec<f32> {
        let mut h = self.down.on(&self.norm.relu(x, t), t);
        h.iter_mut().for_each(|v| *v = v.max(0.0));
        // the context: the mean over all the frames and over each hundred; the last, shorter one is divided by a
        // hundred too, as onnxruntime does: the kept prints were made so
        let segs = t.div_ceil(100);
        let mut ctx = vec![0.0f32; 128 * segs];
        for (c, r) in h.chunks_exact(t).enumerate() {
            let all = r.iter().sum::<f32>() / t as f32;
            for (s, q) in r.chunks(100).enumerate() {
                ctx[c * segs + s] = all + q.iter().sum::<f32>() / 100.0;
            }
        }
        let mut a = self.c1.on(&ctx, segs);
        a.iter_mut().for_each(|v| *v = v.max(0.0));
        let m = self.c2.on(&a, segs);
        // three taps at -d, 0, d: shifted views of the rows with d zeros on each side
        let (d, w) = (self.dil, t + 2 * self.dil);
        let mut p = vec![0.0f32; 128 * w];
        for (o, r) in p.chunks_exact_mut(w).zip(h.chunks_exact(t)) {
            o[d..d + t].copy_from_slice(r);
        }
        let mut y = vec![0.0f32; 32 * t];
        for (k, l) in self.local.iter().enumerate() {
            mul(l, 32, &p[k * d..], w, t, &mut y, t, k > 0);
        }
        for (c, r) in y.chunks_exact_mut(t).enumerate() {
            for (s, q) in r.chunks_mut(100).enumerate() {
                let g = 1.0 / (1.0 + (-m[c * segs + s]).exp());
                q.iter_mut().for_each(|v| *v *= g);
            }
        }
        y
    }
}
pub struct Net {
    head: Vec<Conv2>,
    tdnn: Lin,
    blocks: Vec<(Vec<Dense>, Norm, Lin)>,
    dense: Lin,
    last: Norm,
}
impl Net {
    pub fn load(file: &Path) -> Result<Self> {
        let w = &candle_core::safetensors::load(file, &Device::Cpu)?;
        let mut head = vec![Conv2::new(w, "head.conv1", 1)?];
        for l in ["head.layer1", "head.layer2"] {
            for (n, s) in [("0.conv1", 2), ("0.conv2", 1), ("0.shortcut.0", 2), ("1.conv1", 1), ("1.conv2", 1)] {
                head.push(Conv2::new(w, &format!("{l}.{n}"), s)?);
            }
        }
        head.push(Conv2::new(w, "head.conv2", 2)?);
        let blocks = [(12, 1), (24, 2), (16, 2)]
            .iter()
            .enumerate()
            .map(|(b, &(n, dil))| {
                let b = b + 1;
                let ds = (1..=n)
                    .map(|i| {
                        let p = format!("xvector.block{b}.tdnnd{i}");
                        let l = |s: &str| Lin::new(w, &format!("{p}.{s}"));
                        Ok(Dense {
                            norm: Norm::new(w, &format!("{p}.nonlinear1.batchnorm"))?,
                            down: l("linear1")?,
                            local: (0..3)
                                .map(|k| {
                                    get(w, &format!("{p}.cam_layer.linear_local.weight"))?
                                        .narrow(2, k, 1)?
                                        .contiguous()?
                                        .flatten_all()?
                                        .to_vec1()
                                })
                                .collect::<Result<_>>()?,
                            c1: l("cam_layer.linear1")?,
                            c2: l("cam_layer.linear2")?,
                            dil,
                        })
                    })
                    .collect::<Result<_>>()?;
                Ok((
                    ds,
                    Norm::new(w, &format!("xvector.transit{b}.nonlinear.batchnorm"))?,
                    Lin::new(w, &format!("xvector.transit{b}.linear"))?,
                ))
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            head,
            tdnn: Lin::new(w, "xvector.tdnn.linear")?,
            blocks,
            dense: Lin::new(w, "xvector.dense.linear")?,
            last: Norm::new(w, "xvector.dense.nonlinear.batchnorm")?,
        })
    }
    /// The print of a phrase from its filterbank features, of at least one frame.
    pub fn print(&self, feats: &[[f32; 80]]) -> Vec<f32> {
        let t = feats.len();
        let mut v = vec![0.0f32; 82 * (t + 2)];
        for (i, r) in feats.iter().enumerate() {
            for (b, x) in r.iter().enumerate() {
                v[(b + 1) * (t + 2) + i + 1] = *x;
            }
        }
        let h = &self.head;
        let mut x = h[0].forward(&Plane { v, c: 1, f: 80, t }, true);
        for l in [1, 6] {
            let y = h[l + 1].forward(&h[l].forward(&x, true), false);
            x = add_relu(y, &h[l + 2].forward(&x, false));
            let y = h[l + 4].forward(&h[l + 3].forward(&x, true), false);
            x = add_relu(y, &x);
        }
        let x = h[11].forward(&x, true); // 10 frequencies of 32 channels
                                         // five taps, every second frame
        let (n, half) = (x.c * x.f, (t - 1) / 2 + 1);
        let mut p = vec![0.0f32; n * 5 * half];
        for c in 0..n {
            for k in 0..5 {
                for o in 0..half {
                    let i = (2 * o + k) as isize - 2;
                    if i >= 0 && (i as usize) < t {
                        p[(c * 5 + k) * half + o] = x.v[((c % x.f + 1) * x.c + c / x.f) * (t + 2) + i as usize + 1];
                    }
                }
            }
        }
        let t = half;
        let mut x = self.tdnn.on(&p, t);
        x.iter_mut().for_each(|v| *v = v.max(0.0));
        for (ds, norm, lin) in &self.blocks {
            for d in ds {
                let y = d.on(&x, t);
                x.extend_from_slice(&y);
            }
            x = lin.on(&norm.relu(&x, t), t);
        }
        x.iter_mut().for_each(|v| *v = v.max(0.0));
        let mut s = vec![0.0f32; 1024];
        for (c, r) in x.chunks_exact(t).enumerate() {
            let m = r.iter().sum::<f32>() / t as f32;
            s[c] = m;
            s[512 + c] = (r.iter().map(|v| (v - m) * (v - m)).sum::<f32>() / (t as f32 - 1.0)).sqrt();
        }
        let e = self.dense.on(&s, 1);
        e.iter().enumerate().map(|(i, v)| v * self.last.mul[i] + self.last.plus[i]).collect()
    }
}
