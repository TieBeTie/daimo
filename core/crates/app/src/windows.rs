#[derive(Debug)]
pub struct WindowInfo {
    pub title: String,
    pub x: i32, pub y: i32, pub width: i32, pub height: i32,
    pub focused: bool,
}

pub fn compact(windows: &[WindowInfo]) -> String {
    windows.iter().take(30).map(|w| format!("{}{} @ {},{} {}x{}", if w.focused { "*" } else { "" }, w.title.chars().take(120).collect::<String>().replace(['\n', '\r', ']'], " "), w.x, w.y, w.width, w.height)).collect::<Vec<_>>().join("; ")
}

/// The windows of a windows line one by one, read back by the parser of the format [`compact`] writes
/// (parse_snapshot): each title without the mark of the one in front, and where it stands and how large it is
/// («0,0 768x830»); an editor of the line after them as it is, with no place. The chip «Окна» lists them so.
pub fn listed(line: &str) -> Vec<(String, String)> {
    let body = line.trim().trim_start_matches(crate::compose::WINDOWS).trim_end_matches(']').trim();
    body.split("; ")
        .map(str::trim)
        .filter(|w| !w.is_empty())
        .map(|w| match parse_snapshot(w).pop() {
            Some(v) => (v.title, format!("{},{} {}x{}", v.x, v.y, v.width, v.height)),
            // the line the model reads: a title and where it stands in words
            None => match w.trim_start_matches('*').rsplit_once(" @ ") {
                Some((title, place)) => (title.to_string(), place.to_string()),
                None => (w.strip_prefix("editors: ").unwrap_or(w).to_string(), String::new()),
            },
        })
        .collect()
}

/// A window report written longer ago than this is a closed program's, s: the plugins write theirs every 10 s.
pub const WINDOW_FRESH_S: u64 = 30;

pub fn contexts(dir: &std::path::Path) -> String {
    let Ok(entries) = std::fs::read_dir(dir) else { return String::new() };
    let mut rows = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !(name.starts_with("window-cursor-") || name.starts_with("window-obsidian-")) || !name.ends_with(".json") { continue; }
        if entry.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_none_or(|age| age.as_secs() > WINDOW_FRESH_S) { continue; }
        let Some(v) = std::fs::read_to_string(entry.path()).ok().and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok()) else { continue };
        let app = v["app"].as_str().unwrap_or("");
        if app != "Cursor" && app != "Obsidian" { continue; }
        let projects = v["projects"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).take(5).collect::<Vec<_>>().join(", ");
        let file = v["file"].as_str().unwrap_or("-");
        rows.push(format!("{app} project={projects} file={file}").replace(['\n', '\r', ']'], " "));
    }
    rows.sort();
    rows.truncate(20);
    rows.join("; ")
}

/// The app of the window in front in a windows line ([`compact`]): the last part of the focused title, without its
/// version (`note - Vault - Obsidian 1.15.0`: Obsidian).
pub fn focused_app(windows: &str) -> Option<String> {
    let line = windows.trim().trim_start_matches("[windows:").trim_end_matches(']');
    let focused = line.split("; ").map(str::trim).find_map(|w| w.strip_prefix('*'))?;
    let title = focused.rsplit_once(" @ ").map_or(focused, |(t, _)| t);
    let last = title.rsplit(" - ").next()?;
    let app: Vec<&str> = last.split_whitespace().take_while(|w| !w.starts_with(|c: char| c.is_ascii_digit())).collect();
    (!app.is_empty()).then(|| app.join(" "))
}

/// The name of the vault whose Obsidian window I am in: the focused one, else the one highest in the list.
/// A window title reads `note - vault - Obsidian 1.15.0 @ x,y wxh`.
pub fn obsidian_vault(windows: &str) -> Option<String> {
    let vault_of = |w: &str| -> Option<String> {
        let title = w.trim_start_matches('*').split(" @ ").next()?;
        let head = title.split(" - Obsidian").next().filter(|h| *h != title)?;
        head.rsplit(" - ").next().map(str::to_string)
    };
    let all: Vec<&str> = windows.split("; ").collect();
    all.iter().find(|w| w.starts_with('*')).and_then(|w| vault_of(w)).or_else(|| all.iter().find_map(|w| vault_of(w)))
}

pub fn browser_selection(dir: &std::path::Path, windows: &str) -> String {
    let focused = windows.split("; ").find(|w| w.starts_with('*')).unwrap_or("");
    let browser = if focused.contains(" - Brave @ ") { "brave" }
        else if focused.contains(" - Google Chrome @ ") { "chrome" }
        else { return String::new() };
    let path = dir.join(format!("browser-{browser}.json"));
    if path.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_none_or(|a| a.as_secs() > 60) { return String::new(); }
    let Some(v) = std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok()) else { return String::new() };
    let active = &v["active"];
    let clip = |s: &str| s.chars().take(4000).collect::<String>().replace(['\r', '\n', ']'], " ");
    let selection = clip(active["selection"].as_str().unwrap_or(""));
    if selection.is_empty() { return String::new(); }
    format!("{} page {}, url {}, text «{}»]\n", crate::compose::BROWSER, clip(active["title"].as_str().unwrap_or("")), clip(active["url"].as_str().unwrap_or("")), selection)
}

/// Whether Windows keeps the window out of sight though it counts as visible (DWMWA_CLOAKED): Settings, Realtek
/// Audio Console and the input panel stay so, maximized, behind everything.
#[cfg(windows)]
fn cloaked(hwnd: windows_sys::Win32::Foundation::HWND) -> bool {
    use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    let mut v: u32 = 0;
    let got = unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED as u32, &mut v as *mut u32 as *mut _, 4) };
    got == 0 && v != 0
}

/// A window as the model reads it: its title, where it stands in words (`place`), minimized or not.
pub struct Seen {
    pub title: String,
    pub place: &'static str,
    pub hidden: bool,
    pub focused: bool,
}

/// Where a window (x, y, width, height) stands on the work area (left, top, right, bottom) of its screen, in the
/// words of goto: nearly all of it is full, a part at an edge is left or right, anything else is center.
pub fn place(win: (i32, i32, i32, i32), work: (i32, i32, i32, i32)) -> &'static str {
    let (x, _, w, h) = win;
    let (l, t, r, b) = work;
    let (ww, wh) = ((r - l).max(1) as f32, (b - t).max(1) as f32);
    let (from, to) = ((x - l) as f32 / ww, (x + w - l) as f32 / ww);
    if w as f32 >= 0.9 * ww && h as f32 >= 0.85 * wh {
        "full"
    } else if from <= 0.1 && to <= 0.6 {
        "left"
    } else if from >= 0.4 && to >= 0.9 {
        "right"
    } else {
        "center"
    }
}

/// The windows line the model reads with each phrase: from the front backwards, each where it stands in words, the
/// minimized ones after them by name. No numbers: goto places a window by these same words.
pub fn model_line(seen: impl Iterator<Item = Seen>) -> String {
    let (mut shown, mut hidden) = (Vec::new(), Vec::new());
    for s in seen.take(30) {
        let title = s.title.chars().take(120).collect::<String>().replace(['\n', '\r', ']', ';'], " ");
        if s.hidden {
            hidden.push(title);
        } else {
            shown.push(format!("{}{title} @ {}", if s.focused { "*" } else { "" }, s.place));
        }
    }
    if !hidden.is_empty() {
        shown.push(format!("hidden: {}", hidden.join(", ")));
    }
    shown.join("; ")
}

/// The windows on the screen now as the model reads them (model_line).
#[cfg(windows)]
pub fn for_model() -> String {
    use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetForegroundWindow, GetWindowLongW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW, IsIconic, IsWindowVisible, GWL_EXSTYLE, WS_EX_TOOLWINDOW};
    unsafe extern "system" fn collect(hwnd: HWND, param: LPARAM) -> i32 {
        if IsWindowVisible(hwnd) == 0 || (GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW) != 0 { return 1; }
        // an app of Windows kept ready in the background (Settings, the audio console) is visible yet not drawn
        if cloaked(hwnd) { return 1; }
        let n = GetWindowTextLengthW(hwnd);
        if n <= 0 { return 1; }
        let mut chars = vec![0u16; (n as usize).min(512) + 1];
        let len = GetWindowTextW(hwnd, chars.as_mut_ptr(), chars.len() as i32);
        if len <= 0 { return 1; }
        let mut rect: RECT = std::mem::zeroed();
        if GetWindowRect(hwnd, &mut rect) == 0 || rect.right <= rect.left || rect.bottom <= rect.top { return 1; }
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info);
        let wk = info.rcWork;
        // minimized windows stand far off the screen (-32000)
        let hidden = IsIconic(hwnd) != 0 || rect.right < wk.left - 100 || rect.bottom < wk.top - 100;
        let at = place((rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top), (wk.left, wk.top, wk.right, wk.bottom));
        let seen = &mut *(param as *mut Vec<Seen>);
        seen.push(Seen { title: String::from_utf16_lossy(&chars[..len as usize]), place: if hidden { "" } else { at }, hidden, focused: hwnd == GetForegroundWindow() });
        1
    }
    let mut seen = Vec::<Seen>::new();
    unsafe { EnumWindows(Some(collect), &mut seen as *mut _ as LPARAM); }
    model_line(seen.into_iter())
}

#[cfg(not(windows))]
pub fn for_model() -> String { String::new() }

#[cfg(windows)]
pub fn snapshot() -> String {
    use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetForegroundWindow, GetWindowLongW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW, IsWindowVisible, GWL_EXSTYLE, WS_EX_TOOLWINDOW};
    unsafe extern "system" fn collect(hwnd: HWND, param: LPARAM) -> i32 {
        if IsWindowVisible(hwnd) == 0 || (GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW) != 0 { return 1; }
        // an app of Windows kept ready in the background (Settings, the audio console) is visible yet not drawn
        if cloaked(hwnd) { return 1; }
        let n = GetWindowTextLengthW(hwnd);
        if n <= 0 { return 1; }
        let mut chars = vec![0u16; (n as usize).min(512) + 1];
        let len = GetWindowTextW(hwnd, chars.as_mut_ptr(), chars.len() as i32);
        if len <= 0 { return 1; }
        let mut rect: RECT = std::mem::zeroed();
        if GetWindowRect(hwnd, &mut rect) == 0 || rect.right <= rect.left || rect.bottom <= rect.top { return 1; }
        let entries = &mut *(param as *mut Vec<WindowInfo>);
        entries.push(WindowInfo { title: String::from_utf16_lossy(&chars[..len as usize]), x: rect.left, y: rect.top, width: rect.right - rect.left, height: rect.bottom - rect.top, focused: hwnd == GetForegroundWindow() });
        1
    }
    let mut windows = Vec::<WindowInfo>::new();
    unsafe { EnumWindows(Some(collect), &mut windows as *mut _ as LPARAM); }
    compact(&windows)
}

#[cfg(not(windows))]
pub fn snapshot() -> String { String::new() }

/// Is this the title of the Obsidian window of that vault (`note - vault - Obsidian 1.15.0`)?
pub fn is_vault_window(title: &str, vault: &str) -> bool {
    title.contains(&format!(" - {vault} - Obsidian"))
}

/// Brings the Obsidian window of the vault to the front: a link opened by the system raises whichever window took it.
#[cfg(windows)]
pub fn raise_vault_window(vault: &str) {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{keybd_event, KEYEVENTF_KEYUP, VK_MENU};
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowTextW, IsIconic, IsWindowVisible, SetForegroundWindow, ShowWindow, SW_RESTORE};
    struct Find<'a> { vault: &'a str, found: Option<HWND> }
    unsafe extern "system" fn look(hwnd: HWND, param: LPARAM) -> i32 {
        let find = &mut *(param as *mut Find);
        let mut chars = vec![0u16; 512];
        let len = GetWindowTextW(hwnd, chars.as_mut_ptr(), chars.len() as i32);
        if len > 0 && IsWindowVisible(hwnd) != 0 && is_vault_window(&String::from_utf16_lossy(&chars[..len as usize]), find.vault) {
            find.found = Some(hwnd);
            return 0;
        }
        1
    }
    let mut find = Find { vault, found: None };
    unsafe {
        EnumWindows(Some(look), &mut find as *mut _ as LPARAM);
        if let Some(hwnd) = find.found {
            if IsIconic(hwnd) != 0 { ShowWindow(hwnd, SW_RESTORE); }
            // the system lets only the window that was last touched take the front: a pressed Alt key lets this one
            keybd_event(VK_MENU as u8, 0, 0, 0);
            SetForegroundWindow(hwnd);
            keybd_event(VK_MENU as u8, 0, KEYEVENTF_KEYUP, 0);
        }
    }
}

#[cfg(not(windows))]
pub fn raise_vault_window(_vault: &str) {}

/// Where a window goes: a part of its title and a rectangle in screen pixels.
#[derive(Debug, PartialEq, Eq)]
pub struct Placement { pub title: String, pub x: i32, pub y: i32, pub width: i32, pub height: i32 }

/// `Obsidian | 960,0 960x1040` -> the title part and the rectangle.
pub fn parse_placement(arg: &str) -> Result<Placement, String> {
    let bad = || format!("window: expected `title part | x,y WxH`, got: {arg}");
    let (title, rect) = arg.rsplit_once('|').ok_or_else(bad)?;
    let (pos, size) = rect.trim().split_once(char::is_whitespace).ok_or_else(bad)?;
    let (x, y) = pos.trim().split_once(',').ok_or_else(bad)?;
    let (w, h) = size.trim().split_once(['x', 'X']).ok_or_else(bad)?;
    let num = |s: &str| s.trim().parse::<i32>().map_err(|_| bad());
    let (width, height) = (num(w)?, num(h)?);
    let title = title.trim();
    if title.is_empty() || width <= 0 || height <= 0 { return Err(bad()); }
    Ok(Placement { title: title.to_string(), x: num(x)?, y: num(y)?, width, height })
}

/// How well a title answers the part: 0 it is the part, 1 it holds it, None not at all (case ignored).
fn title_rank(title: &str, part: &str) -> Option<u8> {
    let title = title.trim().to_lowercase();
    if title == part { Some(0) } else if title.contains(part) { Some(1) } else { None }
}

/// The index of the window whose title is the part, else holds it; among equals the focused one first, else the
/// highest in the list.
pub fn find_window(windows: &[WindowInfo], part: &str) -> Option<usize> {
    let part = part.trim().to_lowercase();
    windows.iter().enumerate()
        .filter_map(|(i, w)| title_rank(&w.title, &part).map(|r| (r, !w.focused, i)))
        .min()
        .map(|(_, _, i)| i)
}

/// The visible window whose title holds the part: the focused one, else the highest in the list.
#[cfg(windows)]
fn window_with(part: &str) -> Option<windows_sys::Win32::Foundation::HWND> {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetForegroundWindow, GetWindowTextW, IsWindowVisible};
    // the best (rank, not focused) seen so far, as find_window ranks a list
    struct Find { part: String, best: Option<((u8, bool), HWND)> }
    unsafe extern "system" fn look(hwnd: HWND, param: LPARAM) -> i32 {
        let find = &mut *(param as *mut Find);
        let mut chars = vec![0u16; 512];
        let len = GetWindowTextW(hwnd, chars.as_mut_ptr(), chars.len() as i32);
        if len > 0 && IsWindowVisible(hwnd) != 0 {
            if let Some(rank) = title_rank(&String::from_utf16_lossy(&chars[..len as usize]), &find.part) {
                let key = (rank, hwnd != GetForegroundWindow());
                if find.best.is_none_or(|(best, _)| key < best) {
                    find.best = Some((key, hwnd));
                }
            }
        }
        1
    }
    let mut find = Find { part: part.trim().to_lowercase(), best: None };
    unsafe { EnumWindows(Some(look), &mut find as *mut _ as LPARAM); }
    find.best.map(|(_, hwnd)| hwnd)
}

/// The system lets only the window that was last touched take the front: a pressed Alt key lets this one.
#[cfg(windows)]
fn to_front(hwnd: windows_sys::Win32::Foundation::HWND) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{keybd_event, KEYEVENTF_KEYUP, VK_MENU};
    use windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow;
    unsafe {
        keybd_event(VK_MENU as u8, 0, 0, 0);
        SetForegroundWindow(hwnd);
        keybd_event(VK_MENU as u8, 0, KEYEVENTF_KEYUP, 0);
    }
}

/// The topmost window of any program that covers the screen now, except the ones whose title holds a word of `skip`
/// (the window just placed, the assistant's own window).
#[cfg(windows)]
pub fn covering_other(skip: &[&str]) -> Option<String> {
    let (_, _, w, h) = work_area();
    let skip: Vec<String> = skip.iter().map(|s| s.to_lowercase()).collect();
    parse_snapshot(&snapshot()).into_iter()
        .find(|v| {
            let t = v.title.to_lowercase();
            v.width >= w * 9 / 10 && v.height >= h * 9 / 10 && v.x > -100
                && !skip.iter().any(|s| !s.is_empty() && t.contains(s))
        })
        .map(|v| v.title)
}

#[cfg(not(windows))]
pub fn covering_other(_skip: &[&str]) -> Option<String> { None }

/// Moves and resizes the window whose title holds the part.
#[cfg(windows)]
pub fn place_window(p: &Placement) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, IsZoomed, SetWindowPos, ShowWindow, SWP_SHOWWINDOW, SW_RESTORE};
    let Some(hwnd) = window_with(&p.title) else { return Err(format!("window: no visible window with `{}` in its title", p.title)) };
    unsafe {
        // a maximised or minimised window ignores a new size until it is restored
        if IsIconic(hwnd) != 0 || IsZoomed(hwnd) != 0 { ShowWindow(hwnd, SW_RESTORE); }
        // no SWP_NOZORDER: a null insert-after is HWND_TOP, so the moved window comes above the ones that covered it
        if SetWindowPos(hwnd, std::ptr::null_mut(), p.x, p.y, p.width, p.height, SWP_SHOWWINDOW) == 0 {
            return Err(format!("window: the system refused to move `{}`", p.title));
        }
    }
    to_front(hwnd);
    Ok(())
}

/// Win+Left or Win+Right to the window that has the focus: Windows itself puts it on a half, with no gaps of ours.
#[cfg(windows)]
pub fn press_snap(right: bool) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{keybd_event, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, VK_ESCAPE, VK_LEFT, VK_LWIN, VK_RIGHT};
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    let arrow = if right { VK_RIGHT } else { VK_LEFT } as u8;
    unsafe {
        let before = GetForegroundWindow();
        keybd_event(VK_LWIN as u8, 0, 0, 0);
        keybd_event(arrow, 0, KEYEVENTF_EXTENDEDKEY, 0);
        keybd_event(arrow, 0, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP, 0);
        keybd_event(VK_LWIN as u8, 0, KEYEVENTF_KEYUP, 0);
        // Snap Assist offers the other windows for the free half: close it
        std::thread::sleep(std::time::Duration::from_millis(500));
        // Escape only when Snap Assist took the focus; otherwise it would stop a page loading in the window
        if GetForegroundWindow() != before {
            keybd_event(VK_ESCAPE as u8, 0, 0, 0);
            keybd_event(VK_ESCAPE as u8, 0, KEYEVENTF_KEYUP, 0);
        }
    }
}

/// The window whose title holds the part comes to the front and goes to a half with Win+arrow.
#[cfg(windows)]
pub fn snap_window(title: &str, right: bool) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, ShowWindow, SW_RESTORE};
    let Some(hwnd) = window_with(title) else { return Err(format!("window: no visible window with `{title}` in its title")) };
    // already on its half: no keys, a second Win+arrow would throw it off the half
    let (x, y, w, h) = work_area();
    let half = Placement { title: title.to_string(), x: if right { x + w / 2 } else { x }, y, width: w / 2, height: h };
    if is_placed(&half, BORDER) {
        to_front(hwnd);
        return Ok(());
    }
    unsafe { if IsIconic(hwnd) != 0 { ShowWindow(hwnd, SW_RESTORE); } }
    // Win+arrow goes to the window that has the focus: press only when it is this one, not another of the program
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    for _ in 0..20 {
        to_front(hwnd);
        std::thread::sleep(std::time::Duration::from_millis(100));
        if unsafe { GetForegroundWindow() } == hwnd {
            press_snap(right);
            return Ok(());
        }
    }
    Err(format!("window: `{title}` did not take the focus"))
}

#[cfg(not(windows))]
pub fn press_snap(_right: bool) {}
#[cfg(not(windows))]
pub fn snap_window(_title: &str, _right: bool) -> Result<(), String> { Err("window: only on Windows".into()) }

/// The usable part of the main screen (without the taskbar): x, y, width, height.
#[cfg(windows)]
pub fn work_area() -> (i32, i32, i32, i32) {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETWORKAREA};
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let ok = unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut r as *mut RECT as *mut _, 0) };
    if ok == 0 || r.right <= r.left || r.bottom <= r.top { return (0, 0, 1536, 816); }
    (r.left, r.top, r.right - r.left, r.bottom - r.top)
}

#[cfg(not(windows))]
pub fn work_area() -> (i32, i32, i32, i32) { (0, 0, 1536, 816) }

/// The invisible border of a window is about 7 pixels on each side, so a size may differ by twice that.
pub const BORDER: i32 = 16;

/// Is the window where the placement asks, give or take a few pixels of its invisible border?
pub fn is_at(w: &WindowInfo, p: &Placement, slack: i32) -> bool {
    [(w.x, p.x), (w.y, p.y), (w.width, p.width), (w.height, p.height)].iter().all(|(a, b)| (a - b).abs() <= slack)
}

/// Is the window whose title holds the part already at its place? A window that was restored from the taskbar takes
/// its old place back a moment after it was moved, so a move is checked, not trusted.
pub fn is_placed(p: &Placement, slack: i32) -> bool {
    observed_window(&p.title).is_some_and(|w| is_at(&w, p, slack))
}

/// The actual geometry and focus of the matching window after a placement.
pub fn observed_window(part: &str) -> Option<WindowInfo> {
    let windows = parse_snapshot(&snapshot());
    find_window(&windows, part).and_then(|i| windows.into_iter().nth(i))
}

/// The windows of a snapshot string back as a list (title, position, size); the focus mark is kept.
fn parse_snapshot(s: &str) -> Vec<WindowInfo> {
    s.split("; ").filter_map(|row| {
        let (title, rect) = row.rsplit_once(" @ ")?;
        let (pos, size) = rect.split_once(' ')?;
        let (x, y) = pos.split_once(',')?;
        let (w, h) = size.split_once('x')?;
        Some(WindowInfo { title: title.trim_start_matches('*').to_string(), x: x.parse().ok()?, y: y.parse().ok()?, width: w.parse().ok()?, height: h.parse().ok()?, focused: title.starts_with('*') })
    }).collect()
}

/// Brings the window whose title holds the part to the front, restored if it was minimised.
#[cfg(windows)]
pub fn raise_window(part: &str) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, ShowWindow, SW_RESTORE};
    let Some(hwnd) = window_with(part) else { return Err(format!("no visible window with `{part}` in its title")) };
    unsafe { if IsIconic(hwnd) != 0 { ShowWindow(hwnd, SW_RESTORE); } }
    to_front(hwnd);
    Ok(())
}

/// Maximise the selected window on its own monitor and bring it to the front.
#[cfg(windows)]
pub fn maximize_window(part: &str) -> Result<(), String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsZoomed, ShowWindow, SW_MAXIMIZE};
    let hwnd = window_with(part).ok_or_else(|| format!("window: no visible window with `{part}` in its title"))?;
    unsafe { if IsZoomed(hwnd) == 0 { ShowWindow(hwnd, SW_MAXIMIZE); } }
    to_front(hwnd);
    Ok(())
}

#[cfg(windows)]
pub fn is_maximized(part: &str) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::IsZoomed;
    window_with(part).is_some_and(|hwnd| unsafe { IsZoomed(hwnd) != 0 })
}

#[cfg(not(windows))]
pub fn place_window(_p: &Placement) -> Result<(), String> { Err("window: only on Windows".into()) }

#[cfg(not(windows))]
pub fn maximize_window(_part: &str) -> Result<(), String> { Err("window: only on Windows".into()) }

#[cfg(not(windows))]
pub fn is_maximized(_part: &str) -> bool { false }

#[cfg(not(windows))]
pub fn raise_window(_part: &str) -> Result<(), String> { Err("window: only on Windows".into()) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_placement_reads_title_position_and_size() {
        assert_eq!(parse_placement("Obsidian | 960,0 960x1040"), Ok(Placement { title: "Obsidian".into(), x: 960, y: 0, width: 960, height: 1040 }));
        assert_eq!(parse_placement("a | b | -10,5 300x200").unwrap().title, "a | b");
        assert_eq!(parse_placement("Brave|0,0 800X600").unwrap().width, 800);
    }
    #[test]
    fn a_broken_placement_is_refused_with_the_form() {
        for bad in ["Obsidian", "Obsidian | 0,0", "Obsidian | 0,0 0x100", "| 0,0 10x10", "Obsidian | a,b 10x10"] {
            assert!(parse_placement(bad).unwrap_err().contains("title part | x,y WxH"), "{bad}");
        }
    }
    #[test]
    fn the_focused_window_wins_among_equal_titles() {
        let w = |t: &str, f: bool| WindowInfo { title: t.into(), x: 0, y: 0, width: 9, height: 9, focused: f };
        let list = vec![w("Notes - Obsidian", false), w("Plan - Obsidian", true), w("Page - Brave", false)];
        assert_eq!(find_window(&list, "obsidian"), Some(1));
        assert_eq!(find_window(&list, "BRAVE"), Some(2));
        assert_eq!(find_window(&list, "Cursor"), None);
    }
    /// The demo reset of 2026-12-06: [[goto: daimo @ right]] must take Daimo's window, titled «Daimo», not Obsidian's
    /// «Attention explained - Daimo Demo - Obsidian», which also holds the name and may be the focused one. A window
    /// whose whole title is the name comes before one that only holds it; among equals the focused one wins.
    #[test]
    fn the_window_named_exactly_wins_over_one_that_only_holds_the_name() {
        let w = |t: &str, f: bool| WindowInfo { title: t.into(), x: 0, y: 0, width: 9, height: 9, focused: f };
        let list = vec![w("Attention explained - Daimo Demo - Obsidian", true), w("Daimo", false)];
        assert_eq!(find_window(&list, "daimo"), Some(1), "the exact title though the other is focused");
        assert_eq!(find_window(&list, "DAIMO"), Some(1), "in any case");
        let list = vec![w("Daimo", false), w("Daimo", true)];
        assert_eq!(find_window(&list, "daimo"), Some(1), "the focused among exact titles");
        let list = vec![w("Attention explained - Daimo Demo - Obsidian", true), w("Notes - Obsidian", false)];
        assert_eq!(find_window(&list, "daimo"), Some(0), "with no exact title a part still finds it");
    }
    #[test]
    fn a_window_is_at_its_place_give_or_take_its_border() {
        let p = Placement { title: "Brave".into(), x: 768, y: 0, width: 771, height: 830 };
        let w = |x, y, width, height| WindowInfo { title: "Page - Brave".into(), x, y, width, height, focused: false };
        assert!(is_at(&w(768, 0, 771, 830), &p, BORDER));
        assert!(is_at(&w(761, 0, 785, 837), &p, BORDER), "the invisible border of the window");
        assert!(!is_at(&w(-7, -7, 1550, 830), &p, BORDER), "full screen is not the place");
    }

    #[test]
    fn a_snapshot_reads_back_into_windows() {
        let list = parse_snapshot("*Page - Brave @ -7,-7 1550x830; Notes - Obsidian @ 0,0 768x830");
        assert_eq!((list.len(), list[0].focused, list[0].x, list[1].width), (2, true, -7, 768));
        assert_eq!(list[0].title, "Page - Brave");
    }

    #[test]
    fn selection_is_sent_only_for_the_focused_browser() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("browser-brave.json"), r#"{"active":{"title":"Page","url":"https://example.org/","selection":"chosen"}}"#).unwrap();
        assert!(browser_selection(d.path(), "*Page - Brave @ 0,0 900x900").contains("chosen"));
        assert!(browser_selection(d.path(), "*Editor @ 0,0 900x900; Page - Brave @ 0,0 900x900").is_empty());
    }
    /// Where a window stands, in the words of goto: left, right, full or center of the work area of its screen.
    #[test]
    fn a_window_stands_left_right_full_or_center() {
        let work = (0, 0, 1536, 816);
        assert_eq!(super::place((-7, 0, 1550, 830), work), "full");
        assert_eq!(super::place((0, 0, 768, 816), work), "left");
        assert_eq!(super::place((759, 0, 777, 816), work), "right");
        assert_eq!(super::place((248, 58, 1040, 700), work), "center");
    }
    /// The windows the model reads with each phrase: from the front backwards, each where it stands in words, the
    /// minimized ones after them by their names only; no numbers.
    #[test]
    fn the_model_reads_the_windows_in_order_and_in_words() {
        let seen = [("Daimo", "center", false, true), ("note - Inner Firmament - Obsidian 1.15.1", "right", false, false),
                    ("ChatGPT", "", true, false), ("Sheets - Brave", "left", false, false), ("Discord", "", true, false)];
        let line = super::model_line(seen.iter().map(|(t, p, h, f)| super::Seen { title: t.to_string(), place: p, hidden: *h, focused: *f }));
        assert_eq!(line, "*Daimo @ center; note - Inner Firmament - Obsidian 1.15.1 @ right; Sheets - Brave @ left; hidden: ChatGPT, Discord");
        assert_eq!(listed(&format!("[windows: {line}]"))[1], ("note - Inner Firmament - Obsidian 1.15.1".to_string(), "right".to_string()));
        assert_eq!(focused_app(&line).as_deref(), Some("Daimo"));
    }
    #[test]
    fn a_window_title_names_its_vault() {
        assert!(is_vault_window("Версии - Inner Firmament - Obsidian 1.15.0", "Inner Firmament"));
        assert!(!is_vault_window("Версии - wan-dit-lab - Obsidian 1.15.0", "Inner Firmament"));
    }
    #[test]
    fn the_vault_i_am_in_is_the_obsidian_window_in_front() {
        let s = "Claude @ 0,0 9x9; *Версии - Inner Firmament - Obsidian 1.15.0 @ 0,0 9x9; STATE - wan-dit-lab - Obsidian 1.15.0 @ 0,0 9x9";
        assert_eq!(obsidian_vault(s).as_deref(), Some("Inner Firmament"));
        // the focus is elsewhere: the Obsidian window that is highest in the list
        let s = "*Claude @ 0,0 9x9; STATE - wan-dit-lab - Obsidian 1.15.0 @ 0,0 9x9; Версии - Inner Firmament - Obsidian 1.15.0 @ 0,0 9x9";
        assert_eq!(obsidian_vault(s).as_deref(), Some("wan-dit-lab"));
        assert_eq!(obsidian_vault("*Claude @ 0,0 9x9"), None);
    }
    #[test]
    fn compact_state_keeps_visible_windows_and_geometry_in_order() {
        let entries = vec![WindowInfo { title: "Research - Obsidian".into(), x: 0, y: 0, width: 900, height: 1000, focused: true }, WindowInfo { title: "Page - Brave".into(), x: 900, y: 0, width: 1000, height: 1000, focused: false }];
        let s = compact(&entries);
        assert!(s.contains("Research - Obsidian") && s.contains("Page - Brave"));
        assert!(s.contains("0,0 900x1000") && s.contains("900,0 1000x1000"));
        assert!(s.find("Obsidian") < s.find("Brave"));
    }
    /// The app of the window in front, from the windows line: the last part of its title, without a version.
    #[test]
    fn the_app_in_front_is_the_last_part_of_the_focused_title() {
        assert_eq!(focused_app("[windows: Page - Brave @ 0,0 9x9; *note - Vault - Obsidian 1.15.0 @ 0,0 10x10]").as_deref(), Some("Obsidian"));
        assert_eq!(focused_app("Page - Brave @ 0,0 9x9").as_deref(), None, "none in front");
        assert_eq!(focused_app("*main.rs - work - Cursor @ 1,2 3x4").as_deref(), Some("Cursor"));
    }
    #[test]
    fn editor_contexts_include_each_project_and_active_file() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("window-cursor-1.json"), r#"{"app":"Cursor","projects":["C:/work"],"file":"C:/work/main.rs"}"#).unwrap();
        std::fs::write(d.path().join("window-obsidian-2.json"), r#"{"app":"Obsidian","projects":["C:/vault"],"file":"C:/vault/a.md"}"#).unwrap();
        let s = contexts(d.path());
        assert!(s.contains("C:/work") && s.contains("main.rs") && s.contains("C:/vault") && s.contains("a.md"), "{s}");
    }
}

/// The title of the window in front now, empty when there is none.
#[cfg(windows)]
pub fn foreground_title() -> String {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW};
    let mut chars = vec![0u16; 512];
    // SAFETY: the buffer outlives the call and its length is passed
    let len = unsafe { GetWindowTextW(GetForegroundWindow(), chars.as_mut_ptr(), chars.len() as i32) };
    String::from_utf16_lossy(&chars[..len.max(0) as usize])
}

#[cfg(not(windows))]
pub fn foreground_title() -> String {
    String::new()
}

#[cfg(test)]
mod listed_tests {
    use super::*;

    /// The windows line is read back by the same format it is written in: one window a line with its place, the
    /// editors after them.
    #[test]
    fn the_windows_line_is_read_back_window_by_window() {
        let windows = [
            WindowInfo { title: "note - Vault - Obsidian 1.15.0".into(), x: 0, y: 0, width: 768, height: 830, focused: true },
            WindowInfo { title: "Daimo".into(), x: 10, y: -20, width: 1040, height: 700, focused: false },
        ];
        let line = format!("{} {}; editors: Cursor project=tutor-mcp file=main.rs]", crate::compose::WINDOWS, compact(&windows));
        assert_eq!(listed(&line), vec![
            ("note - Vault - Obsidian 1.15.0".to_string(), "0,0 768x830".to_string()),
            ("Daimo".to_string(), "10,-20 1040x700".to_string()),
            ("Cursor project=tutor-mcp file=main.rs".to_string(), String::new()),
        ], "no brackets, no mark of the one in front");
    }
}
