//! The chat composer stages one image in memory. The provider interface takes PNG.

use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use std::ffi::OsString;
use std::io::{Cursor, Read};
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::{mpsc, Arc};
use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::Graphics::Gdi::{
    GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BI_RGB, DIB_RGB_COLORS,
};
use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW};
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows_sys::Win32::UI::Controls::Dialogs::{
    CommDlgExtendedError, GetOpenFileNameW, OPENFILENAMEW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST,
};
use windows_sys::Win32::UI::Shell::{DragFinish, DragQueryFileW, DragQueryPoint, HDROP};

pub(crate) type Hdrop = HDROP;

const MAX_SOURCE_BYTES: usize = 32 * 1024 * 1024;
const MAX_SOURCE_EDGE: u32 = 8192;
const MAX_SOURCE_PIXELS: u64 = 32 * 1024 * 1024;
const MAX_IMAGE_EDGE: u32 = 1920;
const MAX_PNG_BYTES: usize = 5 * 1024 * 1024;

#[derive(PartialEq, Eq)]
pub struct Attachment {
    name: String,
    png: Vec<u8>,
}

impl std::fmt::Debug for Attachment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Attachment").field("name", &self.name).field("size", &self.png.len()).finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Unreadable,
    Unsupported,
    TooLarge,
    Multiple,
}

impl Error {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Unreadable => "chat.attachment.unreadable",
            Self::Unsupported => "chat.attachment.unsupported",
            Self::TooLarge => "chat.attachment.too_large",
            Self::Multiple => "chat.attachment.multiple",
        }
    }
}

fn check_dimensions(width: u32, height: u32) -> Result<(), Error> {
    if width == 0 || height == 0 {
        return Err(Error::Unreadable);
    }
    if width > MAX_SOURCE_EDGE || height > MAX_SOURCE_EDGE || u64::from(width) * u64::from(height) > MAX_SOURCE_PIXELS {
        return Err(Error::TooLarge);
    }
    Ok(())
}

impl Attachment {
    pub fn from_bytes(name: String, bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() > MAX_SOURCE_BYTES {
            return Err(Error::TooLarge);
        }
        let format = image::guess_format(bytes).map_err(|_| Error::Unsupported)?;
        if !matches!(format, ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Bmp) {
            return Err(Error::Unsupported);
        }
        let mut decoder = ImageReader::with_format(Cursor::new(bytes), format).into_decoder().map_err(|_| Error::Unreadable)?;
        let (width, height) = decoder.dimensions();
        check_dimensions(width, height)?;
        let orientation = decoder.orientation().map_err(|_| Error::Unreadable)?;
        let mut pixels = DynamicImage::from_decoder(decoder).map_err(|_| Error::Unreadable)?;
        pixels.apply_orientation(orientation);
        Self::encode(name, pixels)
    }

    /// Pixels already in memory (a picture of the screen), RGBA rows.
    pub fn from_rgba(name: String, width: u32, height: u32, rgba: Vec<u8>) -> Result<Self, Error> {
        check_dimensions(width, height)?;
        let pixels = image::RgbaImage::from_raw(width, height, rgba).ok_or(Error::Unreadable)?;
        Self::encode(name, DynamicImage::ImageRgba8(pixels))
    }

    fn from_path(path: &Path) -> Result<Self, Error> {
        let name = path.file_name().ok_or(Error::Unreadable)?.to_string_lossy().into_owned();
        let file = std::fs::File::open(path).map_err(|_| Error::Unreadable)?;
        if !file.metadata().map_err(|_| Error::Unreadable)?.is_file() {
            return Err(Error::Unreadable);
        }
        let mut bytes = Vec::new();
        file.take(MAX_SOURCE_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(|_| Error::Unreadable)?;
        Self::from_bytes(name, &bytes)
    }

    fn encode(name: String, mut pixels: DynamicImage) -> Result<Self, Error> {
        if pixels.width().max(pixels.height()) > MAX_IMAGE_EDGE {
            pixels = pixels.thumbnail(MAX_IMAGE_EDGE, MAX_IMAGE_EDGE);
        }
        let mut png = Cursor::new(Vec::new());
        // Normalize 16-bit input as well, so every connector gets the same PNG representation.
        pixels.into_rgba8().write_to(&mut png, ImageFormat::Png).map_err(|_| Error::Unreadable)?;
        let png = png.into_inner();
        if png.len() > MAX_PNG_BYTES {
            return Err(Error::TooLarge);
        }
        Ok(Self { name, png })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn png(&self) -> &[u8] {
        &self.png
    }
}

pub struct Submission {
    pub text: String,
    pub image: Option<(String, Arc<Attachment>)>,
}

#[derive(Default)]
pub(crate) struct Draft {
    chat: Option<String>,
    image: Option<Arc<Attachment>>,
    loading: Option<mpsc::Receiver<Result<Attachment, Error>>>,
    error: Option<Error>,
}

impl Draft {
    pub(crate) fn sync_chat(&mut self, chat: Option<&str>) {
        if self.chat.as_deref() != chat {
            *self = Self { chat: chat.map(str::to_owned), ..Self::default() };
        }
    }

    pub(crate) fn removable(&self) -> bool {
        self.loading.is_some() || self.image.is_some()
    }

    pub(crate) fn clear(&mut self) {
        self.image = None;
        self.loading = None;
        self.error = None;
    }

    pub(crate) fn select(&mut self, source: Result<Source, Error>, clipboard_name: String) {
        self.error = None;
        self.loading = None;
        let source = match source {
            Ok(source) => source,
            Err(error) => {
                self.error = Some(error);
                return;
            }
        };
        let (tx, rx) = mpsc::channel();
        match std::thread::Builder::new().spawn(move || {
            let _ = tx.send(source.load(clipboard_name));
        }) {
            Ok(_) => self.loading = Some(rx),
            Err(_) => self.error = Some(Error::Unreadable),
        }
    }

    pub(crate) fn refresh(&mut self) -> bool {
        let Some(loading) = &self.loading else { return false };
        match loading.try_recv() {
            Ok(Ok(image)) => self.image = Some(Arc::new(image)),
            Ok(Err(error)) => self.error = Some(error),
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => self.error = Some(Error::Unreadable),
        }
        self.loading = None;
        true
    }

    pub(crate) fn caption(&self, locale: &crate::locale::Strings) -> String {
        if self.loading.is_some() {
            return locale.t("chat.attachment.loading");
        }
        match (&self.image, self.error) {
            (Some(image), Some(error)) => format!("{} · {}", image.name, locale.t(error.key())),
            (Some(image), None) => image.name.clone(),
            (None, Some(error)) => locale.t(error.key()),
            (None, None) => String::new(),
        }
    }

    pub(crate) fn submission(&self, text: &str) -> Option<Submission> {
        if self.loading.is_some() {
            return None;
        }
        let text = text.trim();
        let image = self.chat.clone().zip(self.image.clone());
        (!text.is_empty() || image.is_some()).then(|| Submission { text: text.into(), image })
    }
}

pub(crate) enum Source {
    File(PathBuf),
    Encoded(Vec<u8>),
    Bitmap(image::RgbaImage),
}

impl Source {
    fn load(self, clipboard_name: String) -> Result<Attachment, Error> {
        match self {
            Self::File(path) => Attachment::from_path(&path),
            Self::Encoded(bytes) => Attachment::from_bytes(clipboard_name, &bytes),
            Self::Bitmap(rgba) => Attachment::encode(clipboard_name, DynamicImage::ImageRgba8(rgba)),
        }
    }
}

pub(crate) unsafe fn choose_file(hwnd: HWND, title: &str, filter_label: &str) -> Option<Result<Source, Error>> {
    let mut file = vec![0u16; 32768];
    let title: Vec<_> = title.encode_utf16().chain([0]).collect();
    let filter: Vec<_> = format!("{filter_label}\0*.png;*.jpg;*.jpeg;*.bmp\0\0").encode_utf16().collect();
    let mut dialog: OPENFILENAMEW = std::mem::zeroed();
    dialog.lStructSize = std::mem::size_of_val(&dialog) as u32;
    dialog.hwndOwner = hwnd;
    dialog.lpstrTitle = title.as_ptr();
    dialog.lpstrFilter = filter.as_ptr();
    dialog.lpstrFile = file.as_mut_ptr();
    dialog.nMaxFile = file.len() as u32;
    dialog.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
    if GetOpenFileNameW(&mut dialog) == 0 {
        return (CommDlgExtendedError() != 0).then_some(Err(Error::Unreadable));
    }
    let end = file.iter().position(|&ch| ch == 0).unwrap_or(file.len());
    Some(Ok(Source::File(OsString::from_wide(&file[..end]).into())))
}

unsafe fn file_from_drop(drop: HDROP) -> Result<Source, Error> {
    match DragQueryFileW(drop, u32::MAX, null_mut(), 0) {
        1 => {}
        0 => return Err(Error::Unreadable),
        _ => return Err(Error::Multiple),
    }
    let size = DragQueryFileW(drop, 0, null_mut(), 0);
    let mut file = vec![0u16; size as usize + 1];
    let read = DragQueryFileW(drop, 0, file.as_mut_ptr(), size + 1);
    if read == 0 || read != size {
        return Err(Error::Unreadable);
    }
    Ok(Source::File(OsString::from_wide(&file[..read as usize]).into()))
}

pub(crate) unsafe fn dropped_file(drop: HDROP, accepts: impl FnOnce(POINT) -> bool) -> Option<Result<Source, Error>> {
    let mut point = POINT { x: 0, y: 0 };
    let result = (DragQueryPoint(drop, &mut point) != 0 && accepts(point)).then(|| file_from_drop(drop));
    DragFinish(drop);
    result
}

pub(crate) unsafe fn paste(hwnd: HWND) -> Option<Result<Source, Error>> {
    // Standard CF_BITMAP and CF_HDROP. Windows can synthesize CF_BITMAP from CF_DIB.
    const CF_BITMAP: u32 = 2;
    const CF_HDROP: u32 = 15;
    if OpenClipboard(hwnd) == 0 {
        return None;
    }
    struct Clipboard;
    impl Drop for Clipboard {
        fn drop(&mut self) { unsafe { CloseClipboard(); } }
    }
    let _clipboard = Clipboard;
    let png = RegisterClipboardFormatW([b'P' as u16, b'N' as u16, b'G' as u16, 0].as_ptr());
    if png != 0 {
        let memory = GetClipboardData(png);
        if !memory.is_null() {
            let size = GlobalSize(memory);
            if size > MAX_SOURCE_BYTES {
                return Some(Err(Error::TooLarge));
            }
            let data = GlobalLock(memory);
            if !data.is_null() {
                let bytes = std::slice::from_raw_parts(data.cast::<u8>(), size).to_vec();
                GlobalUnlock(memory);
                return Some(Ok(Source::Encoded(bytes)));
            }
        }
    }
    let files = GetClipboardData(CF_HDROP);
    if !files.is_null() {
        return Some(file_from_drop(files));
    }
    let bitmap = GetClipboardData(CF_BITMAP);
    (!bitmap.is_null()).then(|| bitmap_from_clipboard(hwnd, bitmap))
}

unsafe fn bitmap_from_clipboard(hwnd: HWND, bitmap: windows_sys::Win32::Graphics::Gdi::HBITMAP) -> Result<Source, Error> {
    let mut info: BITMAP = std::mem::zeroed();
    if GetObjectW(bitmap, std::mem::size_of_val(&info) as i32, (&mut info as *mut BITMAP).cast()) == 0 {
        return Err(Error::Unreadable);
    }
    let (width, height) = (info.bmWidth as u32, info.bmHeight.unsigned_abs());
    check_dimensions(width, height)?;
    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    let mut dib: BITMAPINFO = std::mem::zeroed();
    dib.bmiHeader.biSize = std::mem::size_of_val(&dib.bmiHeader) as u32;
    dib.bmiHeader.biWidth = width as i32;
    dib.bmiHeader.biHeight = -(height as i32);
    dib.bmiHeader.biPlanes = 1;
    dib.bmiHeader.biBitCount = 32;
    dib.bmiHeader.biCompression = BI_RGB;
    let dc = GetDC(hwnd);
    if dc.is_null() {
        return Err(Error::Unreadable);
    }
    let read = GetDIBits(dc, bitmap, 0, height, pixels.as_mut_ptr().cast(), &mut dib, DIB_RGB_COLORS);
    ReleaseDC(hwnd, dc);
    if read != height as i32 {
        return Err(Error::Unreadable);
    }
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
    image::RgbaImage::from_raw(width, height, pixels).map(Source::Bitmap).ok_or(Error::Unreadable)
}
