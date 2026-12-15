//! An own model over an OpenAI-compatible API, set up from the plus of the assistants: a small window asks only its
//! address and its key (author's decision, 2026-11-27). The address goes to the user's config (openai.base_url), the
//! key to the Windows Credential Manager (never to a file). An empty key keeps the one kept before (a local server
//! needs none). Daimo then asks the server for its models and tries each (brain::api::probe_all): only those that
//! answered with text are listed (openai.models), each marked whether it calls tools.
use std::path::Path;

pub use brain::api::Probed;

/// What the window asks, filled with what is set now.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Fields {
    pub base_url: String,
    pub key: String,
}

/// A server of the own models: its address and the models its last check found. Its key is in the Credential
/// Manager under its own name (secret::key_name).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Server {
    pub base_url: String,
    pub models: Vec<Probed>,
}

fn probed(list: &serde_json::Value) -> Vec<Probed> {
    list.as_array().into_iter().flatten()
        .filter_map(|m| Some(Probed { id: m["id"].as_str()?.to_string(), tools: m["tools"].as_bool().unwrap_or(false), why: None }))
        .collect()
}

/// The servers of the own models (openai.servers), each by its address. A config written before there could be
/// several keeps its one server (openai.base_url with openai.models) as the first.
pub fn servers(openai: &serde_json::Value) -> Vec<Server> {
    if let Some(list) = openai["servers"].as_array() {
        return list.iter()
            .filter_map(|s| Some(Server { base_url: s["base_url"].as_str()?.trim().to_string(), models: probed(&s["models"]) }))
            .filter(|s| !s.base_url.is_empty())
            .collect();
    }
    let base = openai["base_url"].as_str().unwrap_or_default().trim();
    let models = probed(&openai["models"]);
    if base.is_empty() || models.is_empty() {
        return Vec::new();
    }
    vec![Server { base_url: base.to_string(), models }]
}

fn write_servers(standard: &Path, user: &Path, list: &[Server]) -> bool {
    let list: Vec<serde_json::Value> = list.iter().map(|s| serde_json::json!({
        "base_url": s.base_url,
        "models": s.models.iter().map(|m| serde_json::json!({"id": m.id, "tools": m.tools})).collect::<Vec<_>>(),
    })).collect();
    crate::config::set_in_pair(standard, user, "openai", "servers", list.into())
}

fn openai_of(standard: &Path, user: &Path) -> serde_json::Value {
    crate::config::read_pair(standard, user).map(|v| v["openai"].clone()).unwrap_or_default()
}

/// A server's address into the user's config (openai.servers): a new one is added beside the others, one already
/// there keeps its models. False when it could not be written or it is empty.
pub fn keep_settings_pair(standard: &Path, user: &Path, f: &Fields) -> bool {
    let base = f.base_url.trim();
    if base.is_empty() {
        return false;
    }
    let mut list = servers(&openai_of(standard, user));
    if !list.iter().any(|s| s.base_url == base) {
        list.push(Server { base_url: base.to_string(), models: Vec::new() });
    }
    write_servers(standard, user, &list)
}

/// The models of the server `base_url` that answered, kept beside the other servers; the model chosen stays when a
/// server still has it, else the first model of all is chosen, and the address of its server with it
/// (openai.model, openai.base_url). The chosen one, None when no server has a model.
pub fn keep_models(standard: &Path, user: &Path, base_url: &str, found: &[Probed]) -> Option<String> {
    let openai = openai_of(standard, user);
    let mut list = servers(&openai);
    match list.iter_mut().find(|s| s.base_url == base_url) {
        Some(s) => s.models = found.to_vec(),
        None => list.push(Server { base_url: base_url.to_string(), models: found.to_vec() }),
    }
    let (now, now_base) = (openai["model"].as_str().unwrap_or_default(), openai["base_url"].as_str().unwrap_or_default());
    let all: Vec<(&str, &str)> = list.iter().flat_map(|s| s.models.iter().map(move |m| (s.base_url.as_str(), m.id.as_str()))).collect();
    let chosen = all.iter().find(|(b, id)| *id == now && *b == now_base).or_else(|| all.iter().find(|(_, id)| *id == now)).or(all.first()).copied();
    let (base, model) = chosen.map_or((now_base.to_string(), String::new()), |(b, m)| (b.to_string(), m.to_string()));
    let kept = write_servers(standard, user, &list)
        && crate::config::set_in_pair(standard, user, "openai", "model", model.clone().into())
        && crate::config::set_in_pair(standard, user, "openai", "base_url", base.into());
    Some(model).filter(|m| kept && !m.is_empty())
}

/// Every model the checks of the servers found, server after server.
pub fn listed(openai: &serde_json::Value) -> Vec<Probed> {
    servers(openai).into_iter().flat_map(|s| s.models).collect()
}

/// The server a model of the own models is on: the first that has it.
pub fn server_of(openai: &serde_json::Value, model: &str) -> Option<Server> {
    servers(openai).into_iter().find(|s| s.models.iter().any(|m| m.id == model))
}

/// A model of the own servers chosen: it and the address of its server (openai.model, openai.base_url), which the
/// own model starts with. False when no server has it or it could not be written.
pub fn choose(file: &Path, model: &str) -> bool {
    let openai = crate::config::read(file).map(|v| v["openai"].clone()).unwrap_or_default();
    let Some(server) = server_of(&openai, model) else { return false };
    save_selection(file, model.into(), server.base_url.into())
}

pub fn choose_at(file: &Path, model: &str, base_url: &str) -> bool {
    let openai = crate::config::read(file).map(|v| v["openai"].clone()).unwrap_or_default();
    servers(&openai).iter().any(|server| server.base_url == base_url && server.models.iter().any(|m| m.id == model))
        && save_selection(file, model.into(), base_url.into())
}

pub fn save_selection(file: &Path, model: serde_json::Value, base_url: serde_json::Value) -> bool {
    crate::config::set_group(file, &crate::config::user_of(file), "openai", [("model", model), ("base_url", base_url)])
}

pub fn selection(openai: &serde_json::Value) -> (serde_json::Value, serde_json::Value) {
    (openai["model"].clone(), openai["base_url"].clone())
}

/// Whether an own model can answer now: a server with its address, its key and at least one model its check found.
pub fn ready(servers: &[(Server, bool)]) -> bool {
    servers.iter().any(|(s, key)| !s.base_url.is_empty() && *key && !s.models.is_empty())
}

/// Whether the model gets Daimo's tools: false only for a model the check found without tool calling.
pub fn tools_of(openai: &serde_json::Value, model: &str) -> bool {
    let servers = servers(openai);
    servers.iter().find(|s| Some(s.base_url.as_str()) == openai["base_url"].as_str() && s.models.iter().any(|m| m.id == model))
        .and_then(|s| s.models.iter().find(|m| m.id == model))
        .or_else(|| servers.iter().flat_map(|s| &s.models).find(|m| m.id == model))
        .is_none_or(|m| m.tools)
}

/// Where the check of a server stands, model by model, for the window to show it as it goes: every model the server
/// names at once, each waiting, then marked as it answers; one that fails leaves the list.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Checking {
    pub base_url: String,
    pub models: Vec<(String, Check)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    Waiting,
    Text,
    Tools,
}

impl Checking {
    /// A step of the probe: the list of the server, or the result of one model of it.
    pub fn step(&mut self, step: &brain::api::Probe) {
        match step {
            brain::api::Probe::Listed(ids) => self.models = ids.iter().map(|id| (id.clone(), Check::Waiting)).collect(),
            brain::api::Probe::Done(id, None) => self.models.retain(|(m, _)| m != id),
            brain::api::Probe::Done(id, Some(p)) => {
                if let Some((_, c)) = self.models.iter_mut().find(|(m, _)| m == id) {
                    *c = if p.tools { Check::Tools } else { Check::Text };
                }
            }
        }
    }
}

/// The models of the server `base_url` tried and kept: the chosen one, or why none could be listed. Each step goes
/// to `on` as it comes.
pub fn check(standard: &Path, user: &Path, base_url: &str, key: Option<&str>, probe: &brain::api::ProbeCfg, on: &(dyn Fn(&brain::api::Probe) + Sync)) -> Result<Option<String>, String> {
    // the call asked for is of Daimo's own tools, by the schema a turn sends: what the server refuses shows here
    let found = brain::api::probe_all_live(base_url, key, probe, &crate::api_tools::definitions(), on)?;
    for m in found.iter().filter(|m| !m.tools) {
        crate::log::say_log("api", &format!("{} calls no tools, text only: {}", m.id, m.why.as_deref().unwrap_or_default()));
    }
    Ok(keep_models(standard, user, base_url, &found))
}

/// The window, drawn as the menu is (its palette, its font, rounded corners, a header to drag it by), in the calling
/// thread until it is closed: the fields as typed, None when it was cancelled (Esc, Cancel, a click on the cross).
#[cfg(windows)]
pub fn ask(caption: &str, labels: [&str; 2], buttons: [&str; 2], now: &Fields, palette: crate::theme::Palette) -> Option<Fields> {
    use std::cell::RefCell;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_SELECTED};
    use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, SetThreadDpiAwarenessContext};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    const OK: i32 = 1;
    // the address and the key
    const FIELDS: usize = 2;
    const CANCEL: i32 = 2;
    // the layout at 100 % scale: the menu's padding and row height, a field and its label per row
    const W: i32 = 460;
    const PAD: i32 = 20;
    const HEAD: i32 = 52;
    const LABEL: i32 = 22;
    const FIELD: i32 = 34;
    const GAP: i32 = 14;
    const BUTTON_W: i32 = 116;
    const BUTTON_H: i32 = 34;
    const RADIUS: i32 = 8;
    const FONT_PX: i32 = 15;
    const TITLE_PX: i32 = 18;

    struct Look {
        palette: crate::theme::Palette,
        scale: f32,
        font: HFONT,
        title_font: HFONT,
        field_brush: HBRUSH,
        edits: Vec<HWND>,
        labels: Vec<String>,
        caption: String,
        result: Option<Option<Fields>>,
    }
    thread_local! {
        static LOOK: RefCell<Option<Look>> = const { RefCell::new(None) };
    }
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }
    fn px(scale: f32, v: i32) -> i32 {
        (v as f32 * scale).round() as i32
    }
    fn text_of(h: HWND) -> String {
        let mut buf = vec![0u16; 2048];
        // SAFETY: the buffer outlives the call and its length is passed
        let n = unsafe { GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32) };
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }
    /// The box of field i, around its edit control.
    fn field_box(scale: f32, i: usize) -> RECT {
        let top = px(scale, HEAD + i as i32 * (LABEL + FIELD + GAP) + LABEL);
        RECT { left: px(scale, PAD), top, right: px(scale, W - PAD), bottom: top + px(scale, FIELD) }
    }
    fn height() -> i32 {
        HEAD + FIELDS as i32 * (LABEL + FIELD + GAP) + BUTTON_H + PAD + 6
    }
    unsafe fn round(dc: HDC, r: &RECT, fill: u32, edge: u32, radius: i32) {
        let brush = CreateSolidBrush(fill);
        let pen = CreatePen(PS_SOLID, 1, edge);
        let (ob, op) = (SelectObject(dc, brush), SelectObject(dc, pen));
        RoundRect(dc, r.left, r.top, r.right, r.bottom, radius, radius);
        SelectObject(dc, ob);
        SelectObject(dc, op);
        DeleteObject(brush);
        DeleteObject(pen);
    }
    unsafe fn text(dc: HDC, s: &str, r: &mut RECT, color: u32, font: HFONT, flags: u32) {
        let old = SelectObject(dc, font);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, color);
        let mut w: Vec<u16> = s.encode_utf16().collect();
        DrawTextW(dc, w.as_mut_ptr(), w.len() as i32, r, flags | DT_NOPREFIX);
        SelectObject(dc, old);
    }
    unsafe fn finish(hwnd: HWND, got: Option<Fields>) {
        LOOK.with(|l| {
            if let Some(l) = l.borrow_mut().as_mut() {
                l.result = Some(got);
            }
        });
        DestroyWindow(hwnd);
    }
    // a panic stops at the edge of the window procedure instead of ending Daimo (trayui::popup::guarded)
    unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        trayui::popup::guarded(|| unsafe { messages(hwnd, msg, wparam, lparam) }, || unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) })
    }
    unsafe fn messages(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            WM_NCHITTEST => {
                // the header drags the window, as a title bar would
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                let mut r: RECT = std::mem::zeroed();
                GetWindowRect(hwnd, &mut r);
                let head = LOOK.with(|l| l.borrow().as_ref().map_or(HEAD, |l| px(l.scale, HEAD)));
                if y - r.top < head { HTCAPTION as isize } else { HTCLIENT as isize }
            }
            WM_PAINT => {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let dc = BeginPaint(hwnd, &mut ps);
                LOOK.with(|l| {
                    let b = l.borrow();
                    let Some(l) = b.as_ref() else { return };
                    let p = &l.palette;
                    let mut client: RECT = std::mem::zeroed();
                    GetClientRect(hwnd, &mut client);
                    let bg = CreateSolidBrush(p.bg.colorref());
                    FillRect(dc, &client, bg);
                    DeleteObject(bg);
                    let mut head = RECT { left: px(l.scale, PAD), top: 0, right: client.right - px(l.scale, PAD), bottom: px(l.scale, HEAD) };
                    text(dc, &l.caption, &mut head, p.text.colorref(), l.title_font, DT_SINGLELINE | DT_VCENTER);
                    let focus = GetFocus();
                    for (i, label) in l.labels.iter().enumerate() {
                        let f = field_box(l.scale, i);
                        let mut lr = RECT { left: f.left + 2, top: f.top - px(l.scale, LABEL), right: f.right, bottom: f.top - 2 };
                        text(dc, label, &mut lr, p.text_dim.colorref(), l.font, DT_SINGLELINE | DT_BOTTOM | DT_END_ELLIPSIS);
                        let edge = if l.edits.get(i) == Some(&focus) { p.accent } else { p.border };
                        round(dc, &f, p.hover.colorref(), edge.colorref(), px(l.scale, RADIUS));
                    }
                });
                EndPaint(hwnd, &ps);
                0
            }
            WM_CTLCOLOREDIT => {
                // the fields are drawn in the palette: their text and their ground
                let dc = wparam as HDC;
                LOOK.with(|l| {
                    let b = l.borrow();
                    let Some(l) = b.as_ref() else { return 0 };
                    SetTextColor(dc, l.palette.text.colorref());
                    SetBkColor(dc, l.palette.hover.colorref());
                    l.field_brush as isize
                })
            }
            WM_DRAWITEM => {
                let d = &*(lparam as *const DRAWITEMSTRUCT);
                LOOK.with(|l| {
                    let b = l.borrow();
                    let Some(l) = b.as_ref() else { return };
                    let p = &l.palette;
                    let pressed = d.itemState & ODS_SELECTED != 0;
                    let (fill, ink) = if d.CtlID as i32 == OK { (p.accent, p.bg) } else { (p.hover, p.text) };
                    let bg = CreateSolidBrush(p.bg.colorref());
                    FillRect(d.hDC, &d.rcItem, bg);
                    DeleteObject(bg);
                    let mut r = d.rcItem;
                    if pressed {
                        r.top += 1;
                        r.bottom += 1;
                    }
                    round(d.hDC, &r, fill.colorref(), fill.colorref(), px(l.scale, RADIUS));
                    let label = text_of(d.hwndItem);
                    text(d.hDC, &label, &mut r, ink.colorref(), l.font, DT_SINGLELINE | DT_VCENTER | DT_CENTER);
                });
                1
            }
            WM_COMMAND => {
                let (id, note) = ((wparam & 0xFFFF) as i32, ((wparam >> 16) & 0xFFFF) as u32);
                if note == EN_SETFOCUS || note == EN_KILLFOCUS {
                    InvalidateRect(hwnd, std::ptr::null(), 0); // the border of the field in focus takes the accent
                } else if id == OK {
                    let t: Vec<String> = LOOK.with(|l| l.borrow().as_ref().map(|l| l.edits.iter().map(|&e| text_of(e)).collect()).unwrap_or_default());
                    finish(hwnd, Some(Fields { base_url: t[0].clone(), key: t[1].clone() }));
                } else if id == CANCEL {
                    finish(hwnd, None);
                }
                0
            }
            WM_CLOSE => {
                finish(hwnd, None);
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
    // SAFETY: plain Win32 calls on this thread; every pointer lives through its call
    unsafe {
        SetThreadDpiAwarenessContext(-4isize as *mut core::ffi::c_void);
        let hinst = GetModuleHandleW(std::ptr::null());
        let class = wide("TutorOwnModel");
        let wc = WNDCLASSW {
            style: CS_DROPSHADOW,
            lpfnWndProc: Some(proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class.as_ptr(),
        };
        RegisterClassW(&wc); // a second registration fails, which is fine
        let hwnd = CreateWindowExW(WS_EX_TOPMOST, class.as_ptr(), wide(caption).as_ptr(), WS_POPUP, 0, 0, 1, 1, std::ptr::null_mut(), std::ptr::null_mut(), hinst, std::ptr::null());
        if hwnd.is_null() {
            return None;
        }
        let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
        let font = CreateFontW(-px(scale, FONT_PX), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr());
        let title_font = CreateFontW(-px(scale, TITLE_PX), 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr());
        let (edit_class, button_class) = (wide("EDIT"), wide("BUTTON"));
        let values: [&str; FIELDS] = [now.base_url.as_str(), ""];
        let mut edits = Vec::new();
        for (i, value) in values.iter().enumerate() {
            let f = field_box(scale, i);
            let inset = px(scale, 10);
            let line = px(scale, FONT_PX + 6);
            let style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | (ES_AUTOHSCROLL as u32) | if i == FIELDS - 1 { ES_PASSWORD as u32 } else { 0 };
            let e = CreateWindowExW(0, edit_class.as_ptr(), wide(value).as_ptr(), style, f.left + inset, f.top + (f.bottom - f.top - line) / 2,
                f.right - f.left - 2 * inset, line, hwnd, (100 + i) as _, hinst, std::ptr::null());
            SendMessageW(e, WM_SETFONT, font as usize, 1);
            edits.push(e);
        }
        let (w, h) = (px(scale, W), px(scale, height()));
        for (i, (id, label)) in [(CANCEL, buttons[1]), (OK, buttons[0])].into_iter().enumerate() {
            let x = w - px(scale, PAD) - (2 - i as i32) * px(scale, BUTTON_W) - (1 - i as i32) * px(scale, 10);
            let y = h - px(scale, PAD) - px(scale, BUTTON_H);
            let b = CreateWindowExW(0, button_class.as_ptr(), wide(label).as_ptr(), WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                x, y, px(scale, BUTTON_W), px(scale, BUTTON_H), hwnd, id as _, hinst, std::ptr::null());
            SendMessageW(b, WM_SETFONT, font as usize, 1);
        }
        LOOK.with(|l| {
            *l.borrow_mut() = Some(Look {
                palette,
                scale,
                font,
                title_font,
                field_brush: CreateSolidBrush(palette.hover.colorref()),
                edits: edits.clone(),
                labels: labels.iter().map(|s| s.to_string()).collect(),
                caption: caption.to_string(),
                result: None,
            })
        });
        // rounded corners and the border colour of the menu where Windows 11 knows them
        let corners = 2i32;
        DwmSetWindowAttribute(hwnd, 33, (&corners as *const i32).cast(), 4);
        let border = palette.border.colorref();
        DwmSetWindowAttribute(hwnd, 34, (&border as *const u32).cast(), 4);
        // beside the click that asked for it (the plus of «Свои модели», «Добавить» of the picker): the rule of the
        // popups (trayui::popup::anchor), inside the screen it was clicked on
        let mut at = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
        GetCursorPos(&mut at);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST), &mut info);
        let work = (info.rcWork.left, info.rcWork.top, info.rcWork.right, info.rcWork.bottom);
        let (x, y) = trayui::popup::place(trayui::popup::anchor(trayui::popup::Opener::Pointer, (at.x, at.y), work), (w, h), work);
        SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_SHOWWINDOW);
        SetForegroundWindow(hwnd);
        SetFocus(edits[usize::from(!now.base_url.is_empty())]);
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            if IsDialogMessageW(hwnd, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let look = LOOK.with(|l| l.borrow_mut().take());
        let look = look?;
        DeleteObject(look.font);
        DeleteObject(look.title_font);
        DeleteObject(look.field_brush);
        look.result.flatten()
    }
}

#[cfg(not(windows))]
pub fn ask(_: &str, _: [&str; 2], _: [&str; 2], _: &Fields, _: crate::theme::Palette) -> Option<Fields> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_duplicate_model_keeps_its_selected_address_and_tools() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.json");
        let data = serde_json::json!({"openai": {"servers": [
            {"base_url": "https://a.example", "models": [{"id": "shared", "tools": true}]},
            {"base_url": "https://b.example", "models": [{"id": "shared", "tools": false}]}
        ]}});
        std::fs::write(&file, data.to_string()).unwrap();
        assert!(choose_at(&file, "shared", "https://b.example"));
        assert!(!choose_at(&file, "shared", "https://missing.example"));
        let saved = crate::config::read(&file).unwrap();
        assert_eq!(selection(&saved["openai"]), ("shared".into(), "https://b.example".into()));
        assert!(!tools_of(&saved["openai"], "shared"));
    }

    #[test]
    fn the_address_goes_to_the_users_openai_group_and_no_model_is_asked() {
        let d = tempfile::tempdir().unwrap();
        let (s, u) = (d.path().join("standard.json"), d.path().join("user.json"));
        std::fs::write(&s, r#"{"openai": {"base_url": "https://api.openai.com/v1", "model": "", "max_history": 60}}"#).unwrap();
        let f = Fields { base_url: " http://localhost:1234/v1 ".into(), key: String::new() };
        assert!(keep_settings_pair(&s, &u, &f));
        let user: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&u).unwrap()).unwrap();
        assert_eq!(user["openai"], serde_json::json!({"servers": [{"base_url": "http://localhost:1234/v1", "models": []}]}), "trimmed, no key in a file");
        assert!(!keep_settings_pair(&s, &u, &Fields { base_url: " ".into(), key: String::new() }), "no address: nothing kept");
    }

    /// The models that answered are kept with their tool calling; the one chosen stays when it still answers, else
    /// the first that answered is chosen.
    #[test]
    fn the_models_that_answered_are_kept_and_one_is_chosen() {
        let d = tempfile::tempdir().unwrap();
        let (s, u) = (d.path().join("standard.json"), d.path().join("user.json"));
        std::fs::write(&s, r#"{"openai": {"base_url": "http://localhost:1234/v1", "model": "", "models": []}}"#).unwrap();
        let base = "http://localhost:1234/v1";
        let found = [Probed { id: "qwen".into(), tools: true, why: None }, Probed { id: "gemma".into(), tools: false, why: None }];
        assert_eq!(keep_models(&s, &u, base, &found).as_deref(), Some("qwen"), "nothing chosen yet: the first");
        let openai = crate::config::read_pair(&s, &u).unwrap()["openai"].clone();
        assert_eq!(listed(&openai), found.to_vec());
        assert!(tools_of(&openai, "qwen") && !tools_of(&openai, "gemma"), "a model without tool calling gets none");
        assert!(tools_of(&openai, "unknown"), "a model never tried is not held back");
        crate::config::set_in_pair(&s, &u, "openai", "model", "gemma".into());
        assert_eq!(keep_models(&s, &u, base, &found).as_deref(), Some("gemma"), "the chosen one still answers: it stays");
        assert_eq!(keep_models(&s, &u, base, &[]), None, "none answered: none chosen");
        let openai = crate::config::read_pair(&s, &u).unwrap()["openai"].clone();
        assert_eq!(openai["model"], "", "no model that does not answer stays chosen");
    }

    /// A second own model is added beside the first, never in its place: each server keeps its address and the
    /// models of its own check, every model is listed, and choosing one takes the address of its server with it.
    #[test]
    fn a_second_own_model_is_kept_beside_the_first() {
        let d = tempfile::tempdir().unwrap();
        let (s, u) = (d.path().join("config.json"), d.path().join("user.json"));
        // a config of before: one server as openai.base_url and openai.models
        std::fs::write(&s, r#"{"openai": {"base_url": "https://api.openai.com/v1", "model": "", "models": []}}"#).unwrap();
        std::fs::write(&u, r#"{"openai": {"base_url": "http://localhost:1234/v1", "model": "qwen", "models": [{"id": "qwen", "tools": true}]}}"#).unwrap();
        assert_eq!(servers(&openai_of(&s, &u)), vec![Server { base_url: "http://localhost:1234/v1".into(), models: vec![Probed { id: "qwen".into(), tools: true, why: None }] }]);
        let second = "https://generativelanguage.googleapis.com/v1beta/openai";
        assert!(keep_settings_pair(&s, &u, &Fields { base_url: second.into(), key: "k".into() }));
        assert_eq!(keep_models(&s, &u, second, &[Probed { id: "gemini-3-flash".into(), tools: true, why: None }]).as_deref(), Some("qwen"), "the chosen one stays");
        let openai = openai_of(&s, &u);
        let all = servers(&openai);
        assert_eq!(all.iter().map(|s| s.base_url.as_str()).collect::<Vec<_>>(), ["http://localhost:1234/v1", second], "both kept, in their order");
        assert_eq!(listed(&openai).iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["qwen", "gemini-3-flash"]);
        assert_eq!(server_of(&openai, "gemini-3-flash").map(|s| s.base_url), Some(second.to_string()));
        // the same address again keeps its models
        assert!(keep_settings_pair(&s, &u, &Fields { base_url: second.into(), key: String::new() }));
        assert_eq!(servers(&openai_of(&s, &u))[1].models.len(), 1);
        let ready_of = |keys: [bool; 2]| ready(&servers(&openai_of(&s, &u)).into_iter().zip(keys).collect::<Vec<_>>());
        assert!(ready_of([false, true]) && !ready_of([false, false]), "an address, a key and a model that answered");
        assert!(!ready(&[(Server { base_url: "http://x".into(), models: Vec::new() }, true)]), "no model that answered: not ready");
    }

    /// The check is seen as it goes: the whole list of the server at once, each model waiting; one that fails leaves
    /// it, one that answers is marked text only or with tools.
    #[test]
    fn the_check_lists_every_model_at_once_and_drops_each_that_fails() {
        use brain::api::Probe;
        let mut c = Checking { base_url: "http://x".into(), models: Vec::new() };
        c.step(&Probe::Listed(vec!["a".into(), "b".into(), "c".into()]));
        assert_eq!(c.models, [("a".into(), Check::Waiting), ("b".into(), Check::Waiting), ("c".into(), Check::Waiting)]);
        c.step(&Probe::Done("b".into(), None));
        c.step(&Probe::Done("a".into(), Some(Probed { id: "a".into(), tools: false, why: None })));
        assert_eq!(c.models, [("a".into(), Check::Text), ("c".into(), Check::Waiting)]);
        c.step(&Probe::Done("c".into(), Some(Probed { id: "c".into(), tools: true, why: None })));
        assert_eq!(c.models, [("a".into(), Check::Text), ("c".into(), Check::Tools)]);
    }

    #[test]
    fn choosing_a_model_takes_the_address_of_its_server() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("config.json");
        std::fs::write(&file, r#"{"openai": {"base_url": "http://a/v1", "model": "m1", "servers": [{"base_url": "http://a/v1", "models": [{"id": "m1", "tools": true}]}, {"base_url": "http://b/v1", "models": [{"id": "m2", "tools": false}]}]}}"#).unwrap();
        assert!(choose(&file, "m2"));
        let openai = crate::config::read(&file).unwrap()["openai"].clone();
        assert_eq!((openai["model"].as_str(), openai["base_url"].as_str()), (Some("m2"), Some("http://b/v1")));
        assert!(!choose(&file, "none"), "a model no server has is not chosen");
    }
}

/// Opens the window for a few seconds, to look at it (a screenshot is taken meanwhile), then closes it.
///     cargo test --release -p app --bin tutor-core own_model_window -- --ignored
#[cfg(all(test, windows))]
#[test]
#[ignore = "opens a window on the desktop"]
fn own_model_window_opens_in_the_menus_look() {
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(6));
        let class: Vec<u16> = "TutorOwnModel".encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: plain Win32 calls with a valid class name
        unsafe {
            use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_CLOSE};
            let h = FindWindowW(class.as_ptr(), std::ptr::null());
            PostMessageW(h, WM_CLOSE, 0, 0);
        }
    });
    let cfg = crate::config::Config::default();
    let palette = crate::theme::palette_for(&cfg.theme, &cfg.themes, crate::popup::system_dark());
    let now = Fields { base_url: "http://localhost:1234/v1".into(), key: String::new() };
    let s = crate::locale::strings(&cfg.locale);
    let got = ask(&s.t("api.window"), [&s.t("api.base_url"), &s.t("api.key")], [&s.t("api.save"), &s.t("api.cancel")], &now, palette);
    assert_eq!(got, None, "closed: nothing kept");
}
