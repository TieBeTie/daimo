//! A desktop snapshot for the active model. The image stays in memory on Daimo's side.

use base64::Engine;
use std::ptr::{null_mut, NonNull};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    SetStretchBltMode, StretchBlt, BITMAPINFO, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, HALFTONE, SRCCOPY,
};
use windows_sys::Win32::UI::HiDpi::SetThreadDpiAwarenessContext;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

/// Keep one complete view even across monitors, with an encoded size within model request limits.
const MAX_EDGE: i32 = 1920;

fn dimensions(w: i32, h: i32) -> Option<(i32, i32)> {
    if w <= 0 || h <= 0 {
        return None;
    }
    let scale = (f64::from(MAX_EDGE) / f64::from(w.max(h))).min(1.0);
    let scaled = |edge| ((f64::from(edge) * scale).round() as i32).max(1);
    Some((scaled(w), scaled(h)))
}

/// The desktop as the model gets it: RGBA, at most `MAX_EDGE` along the longer side.
pub struct Shot {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl Shot {
    pub fn png(self) -> Result<Vec<u8>, String> {
        tiny_skia::IntSize::from_wh(self.width, self.height)
            .and_then(|size| tiny_skia::Pixmap::from_vec(self.rgba, size))
            .ok_or_else(|| "invalid desktop buffer".to_string())
            .and_then(|pixmap| pixmap.encode_png().map_err(|e| e.to_string()))
    }
}

/// config.json `tool_harness.click_settle`: after a click the screen is looked at every `every_ms` until it has changed
/// and stands still, `most_ms` at the most. A change is more than `still_share` of its pixels: not a caret or a clock.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settle {
    pub every_ms: u64,
    pub most_ms: u64,
    pub still_share: f64,
}

/// Whether more than `share` of the pixels differ.
fn differs(a: &Shot, b: &Shot, share: f64) -> bool {
    if (a.width, a.height) != (b.width, b.height) {
        return true;
    }
    let other = a.rgba.chunks_exact(4).zip(b.rgba.chunks_exact(4)).filter(|(a, b)| a != b).count();
    other as f64 > share * f64::from(a.width) * f64::from(a.height)
}

/// The screen after a click (`look` gives it now), once it has changed from `before` and stands still. None when the
/// answer was cut meanwhile or Windows gives no picture.
pub fn settle(before: Option<&Shot>, cfg: &Settle, cancelled: &dyn Fn() -> bool, mut look: impl FnMut() -> Result<Shot, String>) -> Option<Shot> {
    let start = std::time::Instant::now();
    let mut changed = before.is_none();
    let mut last: Option<Shot> = None;
    loop {
        std::thread::sleep(std::time::Duration::from_millis(cfg.every_ms));
        if cancelled() {
            return None;
        }
        let now = look().ok()?;
        changed |= before.is_some_and(|b| differs(b, &now, cfg.still_share));
        let still = last.as_ref().is_some_and(|l| !differs(l, &now, cfg.still_share));
        if (changed && still) || start.elapsed().as_millis() as u64 >= cfg.most_ms {
            return Some(now);
        }
        last = Some(now);
    }
}

pub fn capture() -> Result<String, String> {
    Ok(base64::engine::general_purpose::STANDARD.encode(shot()?.png()?))
}

/// The whole desktop now.
pub fn shot() -> Result<Shot, String> {
    unsafe {
        let dpi = SetThreadDpiAwarenessContext(-4isize as _);
        let screen = GetDC(null_mut());
        let result = if screen.is_null() {
            Err("Windows did not provide a desktop device context".into())
        } else {
            let result = capture_from(screen);
            ReleaseDC(null_mut(), screen);
            result
        };
        if !dpi.is_null() {
            SetThreadDpiAwarenessContext(dpi);
        }
        result
    }
}

unsafe fn capture_from(screen: windows_sys::Win32::Graphics::Gdi::HDC) -> Result<Shot, String> {
    let (x, y) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
    let (w, h) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
    let (out_w, out_h) = dimensions(w, h).ok_or("Windows returned an empty desktop")?;
    let rgba = grab(screen, (x, y, w, h), (out_w, out_h))?;
    Ok(Shot { rgba, width: out_w as u32, height: out_h as u32 })
}

/// The rectangle `from` of the desktop (x, y, width, height in pixels) as RGBA of the size `to`.
unsafe fn grab(screen: windows_sys::Win32::Graphics::Gdi::HDC, from: (i32, i32, i32, i32), to: (i32, i32)) -> Result<Vec<u8>, String> {
    let ((x, y, w, h), (out_w, out_h)) = (from, to);
    let dst = CreateCompatibleDC(screen);
    if dst.is_null() {
        return Err("could not create a desktop capture buffer".into());
    }
    let mut info: BITMAPINFO = std::mem::zeroed();
    let header = &mut info.bmiHeader;
    header.biSize = std::mem::size_of_val(header) as u32;
    header.biWidth = out_w;
    header.biHeight = -out_h;
    header.biPlanes = 1;
    header.biBitCount = 32;
    header.biCompression = BI_RGB;
    let mut pixels = null_mut();
    let bitmap = CreateDIBSection(dst, &info, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
    let result = match NonNull::new(pixels.cast::<u8>()).filter(|_| !bitmap.is_null()) {
        Some(pixels) => {
            let old = SelectObject(dst, bitmap);
            SetStretchBltMode(dst, HALFTONE);
            let ok = StretchBlt(dst, 0, 0, out_w, out_h, screen, x, y, w, h, SRCCOPY | CAPTUREBLT);
            windows_sys::Win32::Graphics::Gdi::GdiFlush();
            let mut rgba = std::slice::from_raw_parts(pixels.as_ptr(), out_w as usize * out_h as usize * 4).to_vec();
            SelectObject(dst, old);
            if ok == 0 {
                Err("Windows could not capture the desktop".into())
            } else {
                for pixel in rgba.chunks_exact_mut(4) {
                    pixel.swap(0, 2);
                    pixel[3] = 255;
                }
                Ok(rgba)
            }
        }
        None => Err("could not allocate a desktop capture bitmap".into()),
    };
    if !bitmap.is_null() {
        DeleteObject(bitmap);
    }
    DeleteDC(dst);
    result
}

/// The whole desktop at its own resolution, for the eye (eye.rs): RGB rows, and where its top left corner is on the
/// virtual screen, in the pixels the mouse uses (the thread is aware of each monitor's DPI while it looks).
pub struct Desktop {
    pub rgb: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub left: i32,
    pub top: i32,
}

pub fn capture_rgb() -> Result<Desktop, String> {
    unsafe {
        let dpi = SetThreadDpiAwarenessContext(-4isize as _);
        let screen = GetDC(null_mut());
        let result = if screen.is_null() {
            Err("Windows did not provide a desktop device context".into())
        } else {
            let (x, y) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
            let (w, h) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
            let result = if w <= 0 || h <= 0 {
                Err("Windows returned an empty desktop".into())
            } else {
                grab(screen, (x, y, w, h), (w, h)).map(|rgba| Desktop {
                    rgb: rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect(),
                    width: w as u32,
                    height: h as u32,
                    left: x,
                    top: y,
                })
            };
            ReleaseDC(null_mut(), screen);
            result
        };
        if !dpi.is_null() {
            SetThreadDpiAwarenessContext(dpi);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::{differs, dimensions, settle, Settle, Shot};

    /// The frames of a screen, one for each look; the last one stays.
    fn screen(frames: &[u8]) -> impl FnMut() -> Result<Shot, String> + '_ {
        let mut at = 0;
        move || {
            let shade = frames[at.min(frames.len() - 1)];
            at += 1;
            Ok(Shot { rgba: vec![shade; 400], width: 10, height: 10 })
        }
    }

    fn cfg(most_ms: u64) -> Settle {
        Settle { every_ms: 1, most_ms, still_share: 0.01 }
    }

    /// 2026-12-12, LinkedIn: the second click came before the page had changed and took the invitation back. The
    /// picture after a click is the one the screen stopped at, not the one half drawn.
    #[test]
    fn the_screen_after_a_click_is_the_one_that_stands_still() {
        let before = Shot { rgba: vec![0; 400], width: 10, height: 10 };
        let after = settle(Some(&before), &cfg(5000), &|| false, screen(&[0, 0, 60, 120, 200, 200, 90])).unwrap();
        assert_eq!(after.rgba[0], 200, "changed, then two looks the same");
    }

    /// A click that changes nothing, and a page that never stops moving, are waited for `most_ms` and no longer; a
    /// cut-in ends the wait at once.
    #[test]
    fn a_screen_that_does_not_change_or_never_stops_is_taken_as_it_is_in_the_end() {
        let before = Shot { rgba: vec![0; 400], width: 10, height: 10 };
        assert_eq!(settle(Some(&before), &cfg(30), &|| false, screen(&[0])).unwrap().rgba[0], 0);
        let mut n = 0u8;
        let moving = || { n = n.wrapping_add(50); Ok(Shot { rgba: vec![n; 400], width: 10, height: 10 }) };
        assert!(settle(Some(&before), &cfg(30), &|| false, moving).is_some());
        assert!(settle(Some(&before), &cfg(60_000), &|| true, screen(&[0])).is_none());
    }

    /// A blinking caret is no change: only more than `still_share` of the pixels is.
    #[test]
    fn a_few_pixels_are_no_change() {
        let a = Shot { rgba: vec![0; 4000], width: 100, height: 10 };
        let mut b = Shot { rgba: vec![0; 4000], width: 100, height: 10 };
        b.rgba[..20].fill(255);
        assert!(!differs(&a, &b, 0.01), "5 pixels of 1000");
        b.rgba[..80].fill(255);
        assert!(differs(&a, &b, 0.01), "20 pixels of 1000");
        assert!(differs(&a, &Shot { rgba: vec![0; 400], width: 10, height: 10 }, 0.01), "another size");
    }

    #[test]
    fn the_full_desktop_fits_in_one_image_with_its_aspect_ratio() {
        assert_eq!(dimensions(7680, 2160), Some((1920, 540)));
        assert_eq!(dimensions(1080, 3840), Some((540, 1920)));
        assert_eq!(dimensions(1536, 864), Some((1536, 864)));
        assert_eq!(dimensions(0, 864), None);
    }
}
