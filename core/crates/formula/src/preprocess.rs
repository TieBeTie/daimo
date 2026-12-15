use image::imageops::{self, FilterType};
use image::{Rgb, RgbImage};

use crate::Config;

/// PIL's "L" conversion.
fn luma(p: &Rgb<u8>) -> u8 {
    ((19595 * p[0] as u32 + 38470 * p[1] as u32 + 7471 * p[2] as u32 + 0x8000) >> 16) as u8
}

/// The box around the ink (x, y, w, h): the contrast is stretched to 0..255 and what is under the threshold is ink.
fn ink_box(img: &RgbImage, threshold: f32) -> Option<(u32, u32, u32, u32)> {
    let grays: Vec<u8> = img.pixels().map(luma).collect();
    let (mn, mx) = grays.iter().fold((255u8, 0u8), |(a, b), &g| (a.min(g), b.max(g)));
    if mn == mx {
        return None;
    }
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for (i, &g) in grays.iter().enumerate() {
        if (g - mn) as f32 / (mx - mn) as f32 * 255.0 < threshold {
            let (x, y) = (i as u32 % img.width(), i as u32 / img.width());
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
    }
    (x0 != u32::MAX).then_some((x0, y0, x1 - x0 + 1, y1 - y0 + 1))
}

/// PIL's `Image.thumbnail` size: shrink to fit the square, keep the aspect, never enlarge.
fn thumbnail_size(w: u32, h: u32, bound: u32) -> (u32, u32) {
    if bound >= w && bound >= h {
        return (w, h);
    }
    let aspect = w as f64 / h as f64;
    let b = bound as f64;
    let pick = |n: f64, err: &dyn Fn(f64) -> f64| -> u32 {
        let (lo, hi) = (n.floor(), n.ceil());
        (if err(hi) < err(lo) { hi } else { lo }).max(1.0) as u32
    };
    if aspect <= 1.0 {
        (pick(b * aspect, &|n| (aspect - n / b).abs()), bound)
    } else {
        (bound, pick(b / aspect, &|n| if n == 0.0 { 0.0 } else { (aspect - b / n).abs() }))
    }
}

/// One crop to the model input: NCHW float32, three identical channels, `image_size` square. The steps of the Python
/// reference: crop to the ink, resize so the short side is `image_size`, thumbnail into the square, pad, gray,
/// normalise with mean and std.
pub fn preprocess(img: &RgbImage, cfg: &Config) -> Vec<f32> {
    let size = cfg.image_size;
    let cropped = match ink_box(img, cfg.ink_threshold) {
        Some((x, y, w, h)) => imageops::crop_imm(img, x, y, w, h).to_image(),
        None => img.clone(),
    };
    let scale = size as f64 / cropped.width().min(cropped.height()) as f64;
    let round = |v: f64| (v.round_ties_even() as u32).max(1);
    let big = imageops::resize(
        &cropped,
        round(cropped.width() as f64 * scale),
        round(cropped.height() as f64 * scale),
        FilterType::CatmullRom,
    );
    let (w, h) = thumbnail_size(big.width(), big.height(), size);
    let fit = if (w, h) == big.dimensions() { big } else { imageops::resize(&big, w, h, FilterType::CatmullRom) };
    let (left, top) = ((size - w) / 2, (size - h) / 2);
    let pad = (cfg.pad_value as f32 / 255.0 - cfg.mean) / cfg.std;
    let side = size as usize;
    let mut plane = vec![pad; side * side];
    for (x, y, p) in fit.enumerate_pixels() {
        plane[(y + top) as usize * side + (x + left) as usize] = (luma(p) as f32 / 255.0 - cfg.mean) / cfg.std;
    }
    let mut out = Vec::with_capacity(3 * plane.len());
    for _ in 0..3 {
        out.extend_from_slice(&plane);
    }
    out
}
