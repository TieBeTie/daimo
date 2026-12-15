//! The installer as the tutor itself looks: an icon by the clock and a small panel that opens above it, dark, with the
//! amber of the tutor, drawn with GDI as the tutor's own menu is. A click on the icon shows or hides the panel; while
//! the files come the icon is a disc that fills blue and turns green (tray_icon.rs). The panel shows the steps of
//! `wizard::Wizard`; what the buttons do is decided there, what is installed in `install`.

use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateBitmap, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreateSolidBrush, DeleteDC,
    DeleteObject, DrawTextW, EndPaint, FillRect, InvalidateRect, SelectObject, SetBkMode, SetTextColor, DT_END_ELLIPSIS,
    DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, PAINTSTRUCT, SRCCOPY, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, SetThreadDpiAwarenessContext};
use windows_sys::Win32::UI::Shell::{Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow, DispatchMessageW, DrawIconEx,
    GetClientRect, GetMessageW, KillTimer, LoadCursorW, LoadImageW, PostQuitMessage, RegisterClassW, SetForegroundWindow,
    SetTimer, SetWindowPos, ShowWindow, SystemParametersInfoW, TranslateMessage, DI_NORMAL, ICONINFO, IDC_ARROW,
    IMAGE_ICON, MSG, SPI_GETWORKAREA, SWP_NOZORDER, SW_HIDE, SW_SHOW, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::wizard::{transfer_line, Mark, Stage, Step, Wizard, STAGES};

/// What the installer thread and the window share.
pub struct Shared {
    pub wiz: Wizard,
    /// the line of the moment ("Unpacking the program")
    pub status: String,
    pub file: String,
    pub error: Option<String>,
    /// when the stage of the moment began, for the speed of its transfer
    pub stage_started: Option<std::time::Instant>,
    /// the program installed, started at the «Окей» of the end
    pub exe: Option<std::path::PathBuf>,
    /// pause and stop of the transfer (install.rs)
    pub control: std::sync::Arc<crate::install::Control>,
    /// «Остановить» was pressed: the menu asks whether really
    pub asking_stop: bool,
}

/// Starts the installation with the folder of the program and the folder of notes the user chose.
pub type Start = Box<dyn Fn(Option<PathBuf>, Option<PathBuf>) + Send + Sync>;

// colours of the tutor's dark palette (voice/config.json, themes.dark), as 0x00BBGGRR
const BG: u32 = 0x0026_211C; // #1C2126
const BORDER: u32 = 0x004B_4339; // #39434B
const HOVER: u32 = 0x003B_342B; // #2B343B
const TEXT: u32 = 0x00EF_ECE6; // #E6ECEF
const DIM: u32 = 0x0095_8C7F; // #7F8C95
const ACCENT: u32 = 0x001F_9AFF; // #FF9A1F
const ACCENT_HOT: u32 = 0x0040_B0FF;
const ERROR: u32 = 0x0060_60F0; // a soft red
const ON_ACCENT: u32 = 0x0011_0E0C;

// the panel at 100 % scale, about the size of the tutor's menu
const W: i32 = 340;
const H: i32 = 440;
const HEAD_H: i32 = 64;
const PAD: i32 = 20;
/// the gap between the panel and the edge of the work area, by the clock
const MARGIN: i32 = 12;
const TIMER: usize = 1;
const TIMER_MS: u32 = 100;
/// how long the green disc stays by the clock after a hidden installation, before the installer ends
const GREEN_MS: u32 = 4000;
const TRAY_MSG: u32 = 0x8000 + 1; // WM_APP + 1: a click on the icon by the clock

#[derive(Clone, Copy, PartialEq, Eq)]
enum Btn {
    Back,
    Next,
    Change,
    /// the panel goes, the icon by the clock stays (and shows the progress while installing)
    Hide,
    /// before the installation: nothing installed, the installer ends
    Cancel,
}

struct Ui {
    shared: Arc<Mutex<Shared>>,
    start: Start,
    scale: f32,
    hover: Option<Btn>,
    /// the tutor's icon for the clock, before the installation begins
    small_icon: *mut c_void,
    default_program: PathBuf,
    default_notes: PathBuf,
    /// the last frame, to repaint only when something changed
    last_seen: String,
    /// the panel is hidden; the icon by the clock stays
    hidden: bool,
    tray: bool,
    /// ticks of the timer since the installation ended while hidden
    done_ticks: u32,
    /// when the installer began: the clock of the flow of blue in the icon
    born: std::time::Instant,
}

// the window procedure lives on one thread; the raw icon handles never leave it
unsafe impl Send for Ui {}

static UI: Mutex<Option<Ui>> = Mutex::new(None);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn px(v: i32, scale: f32) -> i32 {
    (v as f32 * scale).round() as i32
}

fn rect(l: i32, t: i32, r: i32, b: i32, scale: f32) -> RECT {
    RECT { left: px(l, scale), top: px(t, scale), right: px(r, scale), bottom: px(b, scale) }
}

fn inside(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

/// The second line of the header: where the installation is.
fn step_name(step: Step) -> &'static str {
    match step {
        Step::Welcome => "Setup",
        Step::Folder => "Setup · install location",
        Step::Notes => "Setup · your notes",
        Step::Fetching => "Installing",
        Step::Done => "Ready",
    }
}

/// The buttons of a step: what, where, with which words.
fn buttons(step: Step, error: bool, scale: f32) -> Vec<(Btn, RECT, &'static str)> {
    let (right, bottom) = (W - PAD, H - PAD);
    let next = rect(right - 120, bottom - 34, right, bottom, scale);
    let back = rect(right - 120 - 10 - 96, bottom - 34, right - 120 - 10, bottom, scale);
    let change = rect(right - 110, 236, right, 266, scale);
    // the hide mark in the corner of the header
    let hide = rect(W - 44, 18, W - 14, 46, scale);
    let mut b = match step {
        Step::Welcome => vec![(Btn::Cancel, back, "Cancel"), (Btn::Next, next, "Continue")],
        Step::Folder => vec![(Btn::Back, back, "Back"), (Btn::Change, change, "Change..."), (Btn::Next, next, "Continue")],
        Step::Notes => vec![(Btn::Back, back, "Back"), (Btn::Change, change, "Change..."), (Btn::Next, next, "Install")],
        Step::Fetching => {
            if error {
                vec![(Btn::Next, next, "Close")]
            } else {
                vec![]
            }
        }
        Step::Done => vec![(Btn::Next, next, "Finish")],
    };
    b.push((Btn::Hide, hide, "\u{2014}"));
    b
}

/// The folder picked in the dialog of Windows; None when it is closed.
pub fn ask_folder(description: &str) -> Option<PathBuf> {
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms; \
         $d = New-Object System.Windows.Forms.FolderBrowserDialog; \
         $d.Description = '{}'; \
         if ($d.ShowDialog() -eq 'OK') {{ $d.SelectedPath }}",
        description.replace('\'', "''")
    );
    let mut cmd = spawn::command("powershell");
    cmd.args(["-NoProfile", "-STA", "-Command", &script]);
    let out = cmd.output().ok()?;
    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!path.is_empty()).then(|| PathBuf::from(path))
}

/// Opens the panel and the icon by the clock, and runs until the installer ends.
pub fn run(shared: Arc<Mutex<Shared>>, start: Start, default_program: PathBuf, default_notes: PathBuf) {
    unsafe {
        SetThreadDpiAwarenessContext(-4isize as *mut c_void);
        let hinst = GetModuleHandleW(null());
        let class = wide("DaimoSetupWindow");
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: LoadImageW(hinst, 1usize as *const u16, IMAGE_ICON, 32, 32, 0),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class.as_ptr(),
        };
        RegisterClassW(&wc);
        let title = wide("Daimo setup");
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            0,
            0,
            W,
            H,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );
        if hwnd.is_null() {
            return;
        }
        let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
        // above the clock: the bottom right corner of the work area, where the tutor's menu opens
        let mut work: RECT = std::mem::zeroed();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut work as *mut RECT).cast(), 0);
        let (w, h) = (px(W, scale), px(H, scale));
        SetWindowPos(hwnd, null_mut(), work.right - w - px(MARGIN, scale), work.bottom - h - px(MARGIN, scale), w, h, SWP_NOZORDER);
        // rounded corners and the border colour of the tutor's menu where Windows 11 knows them
        let round = 2i32;
        DwmSetWindowAttribute(hwnd, 33, (&round as *const i32).cast(), 4);
        DwmSetWindowAttribute(hwnd, 34, (&BORDER as *const u32).cast(), 4);
        let small_icon = LoadImageW(hinst, 1usize as *const u16, IMAGE_ICON, 32, 32, 0);
        *UI.lock().unwrap() = Some(Ui {
            shared,
            start,
            scale,
            hover: None,
            small_icon,
            default_program,
            default_notes,
            last_seen: String::new(),
            hidden: false,
            tray: false,
            done_ticks: 0,
            born: std::time::Instant::now(),
        });
        SetTimer(hwnd, TIMER, TIMER_MS, None);
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        if let Some(ui) = UI.lock().unwrap().as_mut() {
            tray_show(hwnd, ui);
        }
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint(hwnd);
            0
        }
        WM_MOUSEMOVE => {
            let (x, y) = ((lparam & 0xffff) as i16 as i32, ((lparam >> 16) & 0xffff) as i16 as i32);
            let mut guard = UI.lock().unwrap();
            if let Some(ui) = guard.as_mut() {
                let (step, error) = {
                    let s = ui.shared.lock().unwrap();
                    (s.wiz.step, s.error.is_some())
                };
                let over = buttons(step, error, ui.scale).into_iter().find(|(_, r, _)| inside(r, x, y)).map(|(b, _, _)| b);
                if over != ui.hover {
                    ui.hover = over;
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            0
        }
        WM_LBUTTONUP => {
            let (x, y) = ((lparam & 0xffff) as i16 as i32, ((lparam >> 16) & 0xffff) as i16 as i32);
            click(hwnd, x, y);
            0
        }
        WM_TIMER => {
            let mut guard = UI.lock().unwrap();
            if let Some(ui) = guard.as_mut() {
                // repaint and redraw the icon when the installation's numbers moved
                let seen = {
                    let s = ui.shared.lock().unwrap();
                    format!(
                        "{:?}{}{}{}{:?}{:?}{}",
                        s.wiz.step, s.wiz.fetched, s.wiz.total, s.status, s.error, s.wiz.stage, s.wiz.bytes_done
                    )
                };
                let installing = {
                    let s = ui.shared.lock().unwrap();
                    s.wiz.step == Step::Fetching && s.error.is_none()
                };
                // while the files come the blue flows: the icon and the header are drawn at every tick
                if seen != ui.last_seen || installing {
                    ui.last_seen = seen;
                    InvalidateRect(hwnd, null(), 0);
                    tray_show(hwnd, ui);
                }
                let (done, failed) = {
                    let s = ui.shared.lock().unwrap();
                    (s.wiz.step == Step::Done, s.error.is_some())
                };
                if ui.hidden && failed {
                    // an error is not left by the clock: the panel comes back with it
                    restore(hwnd, ui);
                } else if ui.hidden && done {
                    ui.done_ticks += 1;
                    if ui.done_ticks * TIMER_MS >= GREEN_MS {
                        tray_remove(hwnd, ui);
                        drop(guard);
                        DestroyWindow(hwnd);
                        return 0;
                    }
                }
            }
            0
        }
        WM_CLOSE => {
            // Alt+F4 while the files come hides the panel instead of cutting the installation
            let mut guard = UI.lock().unwrap();
            if let Some(ui) = guard.as_mut() {
                let installing = {
                    let s = ui.shared.lock().unwrap();
                    s.wiz.step == Step::Fetching && s.error.is_none()
                };
                if installing {
                    hide(hwnd, ui);
                    return 0;
                }
            }
            drop(guard);
            DestroyWindow(hwnd);
            0
        }
        TRAY_MSG => {
            // a click on the icon by the clock shows or hides the panel, as the tutor's icon opens its menu
            if (lparam as u32) == WM_LBUTTONUP {
                let mut guard = UI.lock().unwrap();
                if let Some(ui) = guard.as_mut() {
                    if ui.hidden {
                        restore(hwnd, ui);
                    } else {
                        hide(hwnd, ui);
                    }
                }
            }
            0
        }
        WM_DESTROY => {
            if let Some(ui) = UI.lock().unwrap().as_mut() {
                tray_remove(hwnd, ui);
            }
            KillTimer(hwnd, TIMER);
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// A click: the button under the mouse does what the step says.
unsafe fn click(hwnd: HWND, x: i32, y: i32) {
    let mut guard = UI.lock().unwrap();
    let Some(ui) = guard.as_mut() else { return };
    let (step, error) = {
        let s = ui.shared.lock().unwrap();
        (s.wiz.step, s.error.is_some())
    };
    let Some((btn, _, _)) = buttons(step, error, ui.scale).into_iter().find(|(_, r, _)| inside(r, x, y)) else { return };
    match (btn, step) {
        (Btn::Back, _) => ui.shared.lock().unwrap().wiz.back(),
        (Btn::Change, Step::Folder) => {
            if let Some(d) = ask_folder("Daimo: where to install it (about 3 GB with the models). Pick another drive to keep drive C: free.") {
                ui.shared.lock().unwrap().wiz.install_into = Some(d);
            }
        }
        (Btn::Change, Step::Notes) => {
            if let Some(d) = ask_folder("Daimo: the folder of your notes (an Obsidian vault or any folder of notes and PDFs)") {
                ui.shared.lock().unwrap().wiz.notes = Some(d);
            }
        }
        (Btn::Next, Step::Notes) => {
            let (into, notes) = {
                let mut s = ui.shared.lock().unwrap();
                s.wiz.next();
                (s.wiz.install_into.clone(), s.wiz.notes.clone())
            };
            (ui.start)(into, notes);
        }
        (Btn::Hide, _) => {
            hide(hwnd, ui);
            return;
        }
        (Btn::Cancel, _) | (Btn::Next, Step::Done) | (Btn::Next, Step::Fetching) => {
            drop(guard);
            DestroyWindow(hwnd);
            return;
        }
        (Btn::Next, _) => ui.shared.lock().unwrap().wiz.next(),
        _ => {}
    }
    InvalidateRect(hwnd, null(), 0);
}

unsafe fn paint(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let screen = BeginPaint(hwnd, &mut ps);
    let mut client = std::mem::zeroed::<RECT>();
    GetClientRect(hwnd, &mut client);
    let (cw, ch) = (client.right, client.bottom);
    // drawn off screen and copied at once, so nothing flickers
    let dc = CreateCompatibleDC(screen);
    let bmp = CreateCompatibleBitmap(screen, cw, ch);
    let old = SelectObject(dc, bmp);
    SetBkMode(dc, TRANSPARENT as i32);
    {
        let guard = UI.lock().unwrap();
        if let Some(ui) = guard.as_ref() {
            draw(dc, ui, cw, ch);
        }
    }
    BitBlt(screen, 0, 0, cw, ch, dc, 0, 0, SRCCOPY);
    SelectObject(dc, old);
    DeleteObject(bmp);
    DeleteDC(dc);
    EndPaint(hwnd, &ps);
}

unsafe fn fill(dc: *mut c_void, r: &RECT, colour: u32) {
    let b = CreateSolidBrush(colour);
    FillRect(dc, r, b);
    DeleteObject(b);
}

unsafe fn font(px_height: i32, weight: i32) -> *mut c_void {
    CreateFontW(-px_height, 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr())
}

unsafe fn text(dc: *mut c_void, s: &str, mut r: RECT, colour: u32, f: *mut c_void, flags: u32) {
    let old = SelectObject(dc, f);
    SetTextColor(dc, colour);
    let w = wide(s);
    DrawTextW(dc, w.as_ptr(), -1, &mut r, flags | DT_NOPREFIX);
    SelectObject(dc, old);
}

unsafe fn draw(dc: *mut c_void, ui: &Ui, cw: i32, ch: i32) {
    let sc = ui.scale;
    fill(dc, &RECT { left: 0, top: 0, right: cw, bottom: ch }, BG);
    let (title, mid, normal, small) = (font(px(18, sc), 600), font(px(16, sc), 600), font(px(14, sc), 400), font(px(12, sc), 400));
    let shared = ui.shared.lock().unwrap();
    let step = shared.wiz.step;

    // the header, as the tutor's menu has it: the icon, the name, where we are
    // the tutor's ring and core, the core flowing blue while the files come and green when they are in
    let head = ring_icon(px(40, sc) as usize, if step == Step::Fetching { flow(ui) } else { 0.0 }, step == Step::Done);
    if !head.is_null() {
        DrawIconEx(dc, px(PAD - 4, sc), px(12, sc), head, px(40, sc), px(40, sc), 0, null_mut(), DI_NORMAL);
        DestroyIcon(head);
    }
    text(dc, "Daimo", rect(PAD + 44, 12, W - 50, 34, sc), TEXT, title, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
    text(dc, step_name(step), rect(PAD + 44, 34, W - 50, 52, sc), DIM, small, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
    fill(dc, &rect(0, HEAD_H, W, HEAD_H + 1, sc), BORDER);

    // the page
    let page = |top: i32, bottom: i32| rect(PAD, top, W - PAD, bottom, sc);
    let program = shared.wiz.install_into.clone().map(|d| spawn::names::folder_in(&d)).unwrap_or_else(|| ui.default_program.clone());
    let notes = shared.wiz.notes.clone().unwrap_or_else(|| ui.default_notes.clone());
    let path_box = |label: &str, path: &str| {
        let box_rect = rect(PAD, 196, W - PAD, 228, sc);
        fill(dc, &box_rect, HOVER);
        text(dc, label, page(174, 194), DIM, small, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
        let mut inner = box_rect;
        inner.left += px(10, sc);
        inner.right -= px(8, sc);
        // DT_PATH_ELLIPSIS: the end of the path stays
        text(dc, path, inner, TEXT, small, DT_LEFT | DT_SINGLELINE | DT_VCENTER | 0x4000);
    };
    match step {
        Step::Welcome => {
            text(dc, "Your voice assistant", page(80, 104), TEXT, mid, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
            text(
                dc,
                "Daimo listens when you press F9 and answers by voice. It works with your notes and files.\n\nThe installation takes a few minutes: about 3 GB with the speech models, fetched once. It can go on hidden by the clock.",
                page(112, 330),
                TEXT,
                normal,
                DT_LEFT | DT_WORDBREAK,
            );
        }
        Step::Folder => {
            text(dc, "Where to install", page(80, 104), TEXT, mid, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
            text(
                dc,
                "The program and its models need about 3 GB. Pick another drive if you keep C: free. Settings stay in your profile.",
                page(110, 170),
                DIM,
                small,
                DT_LEFT | DT_WORDBREAK,
            );
            path_box("Folder", &program.display().to_string());
        }
        Step::Notes => {
            text(dc, "Your notes", page(80, 104), TEXT, mid, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
            text(
                dc,
                "The folder Daimo works in: an Obsidian vault or any folder of notes and PDFs. It is made if it does not exist.",
                page(110, 170),
                DIM,
                small,
                DT_LEFT | DT_WORDBREAK,
            );
            path_box("Folder of notes", &notes.display().to_string());
        }
        Step::Fetching => {
            if let Some(e) = &shared.error {
                text(dc, "The installation stopped", page(80, 104), ERROR, mid, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
                text(dc, e, page(112, 330), TEXT, small, DT_LEFT | DT_WORDBREAK);
            } else {
                let w = &shared.wiz;
                let what = match w.stage {
                    Stage::Download => "Downloading the program".to_string(),
                    Stage::Unpack => "Unpacking the program".to_string(),
                    Stage::Models if w.total > 0 => format!("Fetching the models: {} of {}", (w.fetched + 1).min(w.total), w.total),
                    Stage::Models => "Checking the models".to_string(),
                    Stage::Shortcut => "Making the shortcut".to_string(),
                };
                text(dc, &what, page(80, 104), TEXT, mid, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
                let secs = shared.stage_started.map(|t| t.elapsed().as_secs_f64()).unwrap_or(0.0);
                if w.bytes_total > 0 || w.bytes_done > 0 {
                    text(dc, &transfer_line(w.bytes_done, w.bytes_total, secs), page(106, 126), DIM, small, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
                }
                let track = page(134, 142);
                fill(dc, &track, BORDER);
                // bytes when they are known, else files
                let frac = if w.bytes_total > 0 { (w.bytes_done as f32 / w.bytes_total as f32).min(1.0) } else { w.fraction() };
                let mut done = track;
                done.right = track.left + ((track.right - track.left) as f32 * frac) as i32;
                fill(dc, &done, ACCENT);
                text(dc, &shared.file, page(148, 168), DIM, small, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
                // the stages under the bar, done ones ticked, the current one amber
                let names = ["Download the program", "Unpack it", "Fetch the models", "Make the shortcut"];
                for (i, (st, name)) in STAGES.iter().zip(names).enumerate() {
                    let y = 184 + i as i32 * 26;
                    let (mark, colour) = match w.mark(*st) {
                        Mark::Done => ("\u{2713}", DIM),
                        Mark::Now => ("\u{25CF}", ACCENT),
                        Mark::Later => ("\u{25CB}", DIM),
                    };
                    let current = matches!(w.mark(*st), Mark::Now);
                    text(dc, mark, rect(PAD, y, PAD + 20, y + 24, sc), colour, small, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
                    text(dc, name, rect(PAD + 24, y, W - PAD, y + 24, sc), if current { TEXT } else { DIM }, normal, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
                }
                text(dc, "You can hide this panel: the icon by the clock shows the progress.", page(300, 340), DIM, small, DT_LEFT | DT_WORDBREAK);
            }
        }
        Step::Done => {
            text(dc, "Daimo is ready", page(80, 104), TEXT, mid, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
            text(
                dc,
                "It is running: its icon is by the clock. Press F9 to open the microphone and speak. A click on the icon opens its menu.\n\nDaimo starts with Windows. Remove it in Windows settings, Installed apps.",
                page(112, 330),
                TEXT,
                normal,
                DT_LEFT | DT_WORDBREAK,
            );
        }
    }

    // the buttons: the main one amber, the others quiet, the hide mark only a sign
    for (btn, r, label) in buttons(step, shared.error.is_some(), sc) {
        let hot = ui.hover == Some(btn);
        if btn == Btn::Hide {
            if hot {
                fill(dc, &r, HOVER);
            }
            text(dc, label, r, if hot { TEXT } else { DIM }, normal, DT_SINGLELINE | DT_VCENTER | 0x1 /* DT_CENTER */);
            continue;
        }
        let main = btn == Btn::Next;
        let bg = if main {
            if hot { ACCENT_HOT } else { ACCENT }
        } else if hot {
            BORDER
        } else {
            HOVER
        };
        fill(dc, &r, bg);
        text(dc, label, r, if main { ON_ACCENT } else { TEXT }, normal, DT_SINGLELINE | DT_VCENTER | 0x1 /* DT_CENTER */);
    }
    for f in [title, mid, normal, small] {
        DeleteObject(f);
    }
}

unsafe fn hide(hwnd: HWND, ui: &mut Ui) {
    ui.hidden = true;
    ShowWindow(hwnd, SW_HIDE);
    tray_show(hwnd, ui);
}

unsafe fn restore(hwnd: HWND, ui: &mut Ui) {
    ui.hidden = false;
    ShowWindow(hwnd, SW_SHOW);
    SetForegroundWindow(hwnd);
}

/// The icon by the clock: the tutor's own before the installation, then the disc of the progress, with the
/// transfer line as its tooltip.
unsafe fn tray_show(hwnd: HWND, ui: &mut Ui) {
    let (frac, done, tip, installing) = {
        let s = ui.shared.lock().unwrap();
        let w = &s.wiz;
        let installing = matches!(w.step, Step::Fetching | Step::Done) && s.error.is_none();
        let frac = if w.bytes_total > 0 { (w.bytes_done as f32 / w.bytes_total as f32).min(1.0) } else { w.fraction() };
        let done = w.step == Step::Done;
        let secs = s.stage_started.map(|t| t.elapsed().as_secs_f64()).unwrap_or(0.0);
        let tip = if done {
            "Daimo is ready".to_string()
        } else if installing {
            format!("Daimo: {}", transfer_line(w.bytes_done, w.bytes_total, secs))
        } else {
            "Daimo setup".to_string()
        };
        (frac, done, tip, installing)
    };
    let _ = frac; // the progress is in the panel and the tooltip; the icon keeps the tutor's own shape
    let drawn = ring_icon(crate::tray_icon::SIZE, flow(ui), done);
    let icon = if installing || ui.small_icon.is_null() { drawn } else { ui.small_icon };
    let mut data: NOTIFYICONDATAW = std::mem::zeroed();
    data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = 1;
    data.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE;
    data.uCallbackMessage = TRAY_MSG;
    data.hIcon = icon;
    for (i, c) in tip.encode_utf16().take(data.szTip.len() - 1).enumerate() {
        data.szTip[i] = c;
    }
    Shell_NotifyIconW(if ui.tray { NIM_MODIFY } else { NIM_ADD }, &data);
    ui.tray = true;
    DestroyIcon(drawn);
}

/// The phase of the flow of blue in the core: one wave every second and a half.
fn flow(ui: &Ui) -> f32 {
    ui.born.elapsed().as_secs_f32() / 1.5
}

/// The tutor's ring and core as an icon of `size` pixels (tray_icon.rs); the caller destroys it.
unsafe fn ring_icon(size: usize, phase: f32, done: bool) -> *mut c_void {
    let mut bgra = crate::tray_icon::draw(size, phase, done);
    for p in bgra.chunks_mut(4) {
        p.swap(0, 2);
    }
    let n = size as i32;
    let color = CreateBitmap(n, n, 1, 32, bgra.as_ptr().cast());
    let mask_bits = vec![0u8; ((n + 15) / 16 * 2 * n) as usize];
    let mask = CreateBitmap(n, n, 1, 1, mask_bits.as_ptr().cast());
    let info = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
    let icon = CreateIconIndirect(&info);
    DeleteObject(color);
    DeleteObject(mask);
    icon
}

unsafe fn tray_remove(hwnd: HWND, ui: &mut Ui) {
    if !ui.tray {
        return;
    }
    let mut data: NOTIFYICONDATAW = std::mem::zeroed();
    data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = 1;
    Shell_NotifyIconW(NIM_DELETE, &data);
    ui.tray = false;
}
