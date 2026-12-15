//! The browser extension loaded with no hand of the person (2026-12-03, the author: a tester sets up nothing). Chrome
//! has had no silent way for an extension outside its store since 137 (`--load-extension` removed, the debugging
//! protocol's `Extensions.loadUnpacked` gone at the next start), so Daimo does on the page of extensions what the
//! person did by hand: «Developer mode» on, «Load unpacked», the folder typed into the dialog, «Select Folder».
//!
//! Each control is found by what the browser itself names it, never by its words, so any language works: the page's
//! HTML ids `devMode` and `loadUnpacked` (Chrome, Brave and the other browsers of Chromium's own page), the dialog's
//! control ids 1152 (the folder) and 1 (the button) of Windows' common dialog. Brave's switch answers no call of
//! UI Automation, so a switch that stays off is clicked with the mouse at its middle and the cursor put back. Every
//! step goes to the journal with its yes or no; the proof is still the extension's first message (extension::Wait).

use std::path::Path;
use std::time::Duration;

/// A control found on the screen, as the [`Screen`] that found it knows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Control(pub usize);

/// What the steps need of the screen: the real one is UI Automation and Win32 (`UiaScreen`), the tests fake it.
pub trait Screen {
    /// Types `url` into the address bar of the browser's new tab and sends it, looking for that tab until `wait` is over.
    fn open(&mut self, url: &str, wait: Duration) -> bool;
    /// The element with this HTML id in a window of the browser, looked for until `wait` is over.
    fn find(&mut self, id: &str, wait: Duration) -> Option<Control>;
    /// Switches the element by its own pattern (Toggle, else Invoke); false when it has neither.
    fn switch(&mut self, c: Control) -> bool;
    /// Presses the element by its Invoke pattern.
    fn press(&mut self, c: Control) -> bool;
    /// A click of the mouse at the middle of the element, the cursor put back where it was.
    fn click(&mut self, c: Control) -> bool;
    /// The dialog of choosing a folder that the browser opened, looked for until `wait` is over.
    fn dialog(&mut self, wait: Duration) -> Option<Control>;
    /// The control of the dialog with this Win32 class and id.
    fn dialog_control(&mut self, dialog: Control, class: &str, id: i32) -> Option<Control>;
    /// Puts `text` into a Win32 control (WM_SETTEXT).
    fn set_text(&mut self, c: Control, text: &str) -> bool;
    /// Clicks a Win32 button (BM_CLICK).
    fn click_button(&mut self, c: Control) -> bool;
}

/// How long each look waits: the page after it was opened, the button after the switch, the dialog after the press.
#[derive(Debug, Clone, Copy)]
pub struct Waits {
    pub page: Duration,
    pub button: Duration,
    pub dialog: Duration,
}

impl From<&crate::config::ExtensionLoadWaits> for Waits {
    fn from(w: &crate::config::ExtensionLoadWaits) -> Self {
        Self { page: Duration::from_secs_f64(w.page), button: Duration::from_secs_f64(w.button), dialog: Duration::from_secs_f64(w.dialog) }
    }
}

/// On a thread of its own, once Daimo asked `browser` for a blank tab: the page typed into it and the extension in
/// `folder` loaded there, each step to the journal.
pub fn spawn(browser: &'static str, page: String, folder: std::path::PathBuf, waits: Waits) {
    on_screen(browser, move |screen| {
        let _ = load(screen, &page, &folder, waits, |name, ok, why| crate::journal::extension(name, browser, ok, why));
    });
}

/// On a thread of its own, once Daimo asked `browser` for a blank tab: the page typed into it, to the journal.
pub fn spawn_open(browser: &'static str, page: String, wait: Duration) {
    on_screen(browser, move |screen| {
        let typed = screen.open(&page, wait);
        crate::journal::extension("reload_page_typed", browser, typed, &page);
    });
}

#[cfg(windows)]
fn on_screen(browser: &'static str, work: impl FnOnce(&mut UiaScreen) + Send + 'static) {
    let Some(exe) = crate::browsers::by_name(browser).map(|b| b.exe) else {
        return crate::journal::extension("auto_screen", browser, false, "not a browser of the table");
    };
    std::thread::spawn(move || match UiaScreen::new(exe) {
        Ok(mut screen) => work(&mut screen),
        Err(why) => crate::journal::extension("auto_screen", browser, false, &why),
    });
}

#[cfg(not(windows))]
fn on_screen<F>(browser: &'static str, _: F) {
    crate::journal::extension("auto_screen", browser, false, "no screen to work on here");
}

/// Loads the extension in `folder` on the page of extensions already open; each step is told to `step` (its name,
/// yes or no, what it found). Err names the step that failed.
pub fn load(screen: &mut impl Screen, page: &str, folder: &Path, waits: Waits, mut step: impl FnMut(&str, bool, &str)) -> Result<(), String> {
    // Chrome opens none of its own pages asked on its command line (it shows a new tab): Daimo asks for about:blank,
    // then types the page into that tab's address bar
    if !screen.open(page, waits.page) {
        return fail(&mut step, "auto_open", "no tab of about:blank with an address bar");
    }
    step("auto_open", true, page);
    // developer mode already on shows the button at once; a press of the switch would then turn it off
    let button = match screen.find("loadUnpacked", Duration::ZERO) {
        Some(button) => {
            step("auto_page", true, "loadUnpacked");
            step("auto_dev_mode", true, "already on");
            button
        }
        None => {
            let Some(dev) = screen.find("devMode", waits.page) else { return fail(&mut step, "auto_page", "no devMode on the page of extensions") };
            step("auto_page", true, "devMode");
            let (button, how) = match screen.find("loadUnpacked", Duration::ZERO) {
                Some(b) => (b, "already on"),
                None => {
                    let by_pattern = screen.switch(dev);
                    match screen.find("loadUnpacked", waits.button).filter(|_| by_pattern) {
                        Some(b) => (b, "its pattern"),
                        None => {
                            screen.click(dev);
                            match screen.find("loadUnpacked", waits.button) {
                                Some(b) => (b, "the mouse"),
                                None => return fail(&mut step, "auto_dev_mode", "stayed off after its pattern and one click"),
                            }
                        }
                    }
                }
            };
            step("auto_dev_mode", true, how);
            button
        }
    };
    if !screen.press(button) {
        return fail(&mut step, "auto_load_button", "it took no press");
    }
    step("auto_load_button", true, "");
    let Some(dialog) = screen.dialog(waits.dialog) else { return fail(&mut step, "auto_dialog", "no dialog of choosing a folder") };
    step("auto_dialog", true, "");
    let folder = folder.to_string_lossy();
    match screen.dialog_control(dialog, "Edit", 1152) {
        Some(field) if screen.set_text(field, &folder) => step("auto_folder", true, ""),
        Some(_) => return fail(&mut step, "auto_folder", "the folder field took no text"),
        None => return fail(&mut step, "auto_folder", "no folder field (Edit 1152)"),
    }
    match screen.dialog_control(dialog, "Button", 1) {
        Some(select) if screen.click_button(select) => {
            step("auto_selected", true, "");
            Ok(())
        }
        Some(_) => fail(&mut step, "auto_selected", "the button took no click"),
        None => fail(&mut step, "auto_selected", "no button to choose (Button 1)"),
    }
}

/// The screen of this computer: UI Automation for the page of extensions, Win32 for the dialog of Windows.
#[cfg(windows)]
pub struct UiaScreen {
    automation: windows::Win32::UI::Accessibility::IUIAutomation,
    /// the program of the browser (msedge.exe, chrome.exe…): its windows are looked at, no other's
    exe: String,
    held: Vec<Held>,
}

#[cfg(windows)]
enum Held {
    Element(windows::Win32::UI::Accessibility::IUIAutomationElement),
    Window(isize),
}

#[cfg(windows)]
impl UiaScreen {
    /// Starts COM on this thread (each load runs on a thread of its own) and UI Automation.
    pub fn new(exe: &str) -> Result<Self, String> {
        use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
        use windows::Win32::UI::Accessibility::CUIAutomation;
        // SAFETY: COM is started on this thread before the first object of it
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let automation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).map_err(|e| format!("UI Automation: {e}"))?;
            Ok(Self { automation, exe: exe.to_lowercase(), held: Vec::new() })
        }
    }

    fn hold(&mut self, h: Held) -> Control {
        self.held.push(h);
        Control(self.held.len() - 1)
    }

    fn element(&self, c: Control) -> Option<&windows::Win32::UI::Accessibility::IUIAutomationElement> {
        match self.held.get(c.0) {
            Some(Held::Element(e)) => Some(e),
            _ => None,
        }
    }

    fn window(&self, c: Control) -> Option<isize> {
        match self.held.get(c.0) {
            Some(Held::Window(h)) => Some(*h),
            _ => None,
        }
    }

    /// The first element with this property in a window of the browser, looked for until `wait` is over.
    fn find_by(&mut self, property: windows::Win32::UI::Accessibility::UIA_PROPERTY_ID, value: &str, wait: Duration) -> Option<Control> {
        use windows::Win32::UI::Accessibility::TreeScope_Descendants;
        let deadline = std::time::Instant::now() + wait;
        loop {
            // SAFETY: calls of UI Automation on the thread that started COM
            let found = unsafe {
                let condition = self.automation.CreatePropertyCondition(property, &windows::core::VARIANT::from(value)).ok();
                condition.and_then(|condition| {
                    Self::windows_of(&self.processes()).into_iter().find_map(|(h, _)| {
                        let window = self.automation.ElementFromHandle(windows::Win32::Foundation::HWND(h)).ok()?;
                        window.FindFirst(TreeScope_Descendants, &condition).ok()
                    })
                })
            };
            if let Some(e) = found {
                return Some(self.hold(Held::Element(e)));
            }
            if std::time::Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    /// The first element of this name (the card of an extension is named by the extension).
    #[cfg(test)]
    pub fn find_named(&mut self, name: &str, wait: Duration) -> Option<Control> {
        self.find_by(windows::Win32::UI::Accessibility::UIA_NamePropertyId, name, wait)
    }

    /// The processes of the browser's program, by id.
    fn processes(&self) -> Vec<u32> {
        use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
        let mut out = Vec::new();
        // SAFETY: the snapshot is read entry by entry into a struct of the size it states, then closed
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap.is_null() || snap == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
                return out;
            }
            let mut e: PROCESSENTRY32W = std::mem::zeroed();
            e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            let mut ok = Process32FirstW(snap, &mut e) != 0;
            while ok {
                let end = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                if String::from_utf16_lossy(&e.szExeFile[..end]).to_lowercase() == self.exe {
                    out.push(e.th32ProcessID);
                }
                ok = Process32NextW(snap, &mut e) != 0;
            }
            windows_sys::Win32::Foundation::CloseHandle(snap);
        }
        out
    }

    /// The visible top windows of these processes, with their class.
    fn windows_of(pids: &[u32]) -> Vec<(isize, String)> {
        use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, GetWindowThreadProcessId, IsWindowVisible};
        struct Seen<'a> {
            pids: &'a [u32],
            out: Vec<(isize, String)>,
        }
        unsafe extern "system" fn each(h: windows_sys::Win32::Foundation::HWND, l: isize) -> i32 {
            // SAFETY: l is the Seen passed below, alive for the whole enumeration
            let seen = unsafe { &mut *(l as *mut Seen) };
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(h, &mut pid) };
            if seen.pids.contains(&pid) && unsafe { IsWindowVisible(h) } != 0 {
                let mut class = [0u16; 64];
                let n = unsafe { GetClassNameW(h, class.as_mut_ptr(), class.len() as i32) }.max(0) as usize;
                seen.out.push((h as isize, String::from_utf16_lossy(&class[..n])));
            }
            1
        }
        let mut seen = Seen { pids, out: Vec::new() };
        // SAFETY: the callback reads the Seen through the pointer only during this call
        unsafe { EnumWindows(Some(each), &mut seen as *mut Seen as isize) };
        seen.out
    }
}

#[cfg(windows)]
impl Screen for UiaScreen {
    fn open(&mut self, url: &str, wait: Duration) -> bool {
        use windows::Win32::UI::Accessibility::{IUIAutomationValuePattern, TreeScope_Descendants, UIA_ControlTypePropertyId, UIA_EditControlTypeId, UIA_ValuePatternId};
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VK_RETURN};
        use windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow;
        let deadline = std::time::Instant::now() + wait;
        loop {
            // the window whose tab is the blank page just asked for: its title is its address in every language
            let blank = Self::windows_of(&self.processes()).into_iter().find(|(h, class)| class.starts_with("Chrome_WidgetWin") && title(*h).starts_with("about:blank"));
            if let Some((h, _)) = blank {
                // SAFETY: calls of UI Automation on the thread that started COM, then one key to the window brought forward
                let typed = unsafe {
                    let edit = self.automation.CreatePropertyCondition(UIA_ControlTypePropertyId, &windows::core::VARIANT::from(UIA_EditControlTypeId.0)).ok().and_then(|edit| {
                        // a blank page has no field of its own: the first one is the address bar
                        self.automation.ElementFromHandle(windows::Win32::Foundation::HWND(h)).ok()?.FindFirst(TreeScope_Descendants, &edit).ok()
                    });
                    edit.is_some_and(|edit| {
                        SetForegroundWindow(h as _);
                        let _ = edit.SetFocus();
                        let set = edit.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).and_then(|v| v.SetValue(&windows::core::BSTR::from(url))).is_ok();
                        let key = |flags| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_RETURN, wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } } };
                        let enter = [key(0), key(KEYEVENTF_KEYUP)];
                        set && SendInput(2, enter.as_ptr(), std::mem::size_of::<INPUT>() as i32) == 2
                    })
                };
                if typed {
                    return true;
                }
            }
            if std::time::Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    fn find(&mut self, id: &str, wait: Duration) -> Option<Control> {
        self.find_by(windows::Win32::UI::Accessibility::UIA_AutomationIdPropertyId, id, wait)
    }

    fn switch(&mut self, c: Control) -> bool {
        use windows::Win32::UI::Accessibility::{IUIAutomationInvokePattern, IUIAutomationTogglePattern, UIA_InvokePatternId, UIA_TogglePatternId};
        let Some(e) = self.element(c) else { return false };
        // SAFETY: calls of UI Automation on the thread that started COM
        unsafe {
            if let Ok(t) = e.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId) {
                return t.Toggle().is_ok();
            }
            e.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId).and_then(|i| i.Invoke()).is_ok()
        }
    }

    fn press(&mut self, c: Control) -> bool {
        use windows::Win32::UI::Accessibility::{IUIAutomationInvokePattern, UIA_InvokePatternId};
        let Some(e) = self.element(c) else { return false };
        // SAFETY: calls of UI Automation on the thread that started COM
        unsafe { e.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId).and_then(|i| i.Invoke()).is_ok() }
    }

    fn click(&mut self, c: Control) -> bool {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEINPUT};
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetCursorPos, SetCursorPos, SetForegroundWindow};
        let Some(e) = self.element(c) else { return false };
        // SAFETY: the window comes to the front, the cursor goes to the middle of the element, one click, and back
        unsafe {
            let Ok(r) = e.CurrentBoundingRectangle() else { return false };
            if r.right <= r.left || r.bottom <= r.top {
                return false;
            }
            if let Some((h, _)) = Self::windows_of(&self.processes()).into_iter().find(|(_, class)| class.starts_with("Chrome_WidgetWin")) {
                SetForegroundWindow(h as _);
            }
            let mut was = std::mem::zeroed();
            GetCursorPos(&mut was);
            SetCursorPos((r.left + r.right) / 2, (r.top + r.bottom) / 2);
            let input = |flags| INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } } };
            let both = [input(MOUSEEVENTF_LEFTDOWN), input(MOUSEEVENTF_LEFTUP)];
            let sent = SendInput(2, both.as_ptr(), std::mem::size_of::<INPUT>() as i32);
            std::thread::sleep(Duration::from_millis(50));
            SetCursorPos(was.x, was.y);
            sent == 2
        }
    }

    fn dialog(&mut self, wait: Duration) -> Option<Control> {
        let deadline = std::time::Instant::now() + wait;
        loop {
            if let Some((h, _)) = Self::windows_of(&self.processes()).into_iter().find(|(_, class)| class == "#32770") {
                return Some(self.hold(Held::Window(h)));
            }
            if std::time::Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    fn dialog_control(&mut self, dialog: Control, class: &str, id: i32) -> Option<Control> {
        use windows_sys::Win32::UI::WindowsAndMessaging::{EnumChildWindows, GetClassNameW, GetDlgCtrlID};
        let parent = self.window(dialog)?;
        struct Look<'a> {
            class: &'a str,
            id: i32,
            found: Option<isize>,
        }
        unsafe extern "system" fn each(h: windows_sys::Win32::Foundation::HWND, l: isize) -> i32 {
            // SAFETY: l is the Look passed below, alive for the whole enumeration
            let look = unsafe { &mut *(l as *mut Look) };
            let mut name = [0u16; 64];
            let n = unsafe { GetClassNameW(h, name.as_mut_ptr(), name.len() as i32) }.max(0) as usize;
            if String::from_utf16_lossy(&name[..n]) == look.class && unsafe { GetDlgCtrlID(h) } == look.id {
                look.found = Some(h as isize);
                return 0;
            }
            1
        }
        let mut look = Look { class, id, found: None };
        // SAFETY: the callback reads the Look through the pointer only during this call
        unsafe { EnumChildWindows(parent as _, Some(each), &mut look as *mut Look as isize) };
        look.found.map(|h| self.hold(Held::Window(h)))
    }

    fn set_text(&mut self, c: Control, text: &str) -> bool {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_SETTEXT};
        let Some(h) = self.window(c) else { return false };
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: the text ends in 0 and lives through the call
        unsafe { SendMessageW(h as _, WM_SETTEXT, 0, wide.as_ptr() as isize) != 0 }
    }

    fn click_button(&mut self, c: Control) -> bool {
        use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, BM_CLICK};
        let Some(h) = self.window(c) else { return false };
        // posted, not sent: the dialog closes in its own loop and nothing here waits for it
        // SAFETY: a message to a window of the dialog found above
        unsafe { PostMessageW(h as _, BM_CLICK, 0, 0) != 0 }
    }
}

/// The title of a window.
#[cfg(windows)]
fn title(h: isize) -> String {
    let mut text = [0u16; 256];
    // SAFETY: the buffer's length is the one given
    let n = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetWindowTextW(h as _, text.as_mut_ptr(), text.len() as i32) }.max(0) as usize;
    String::from_utf16_lossy(&text[..n])
}

/// Tells the failed step and gives its error, named by the step.
fn fail(step: &mut impl FnMut(&str, bool, &str), name: &str, why: &str) -> Result<(), String> {
    step(name, false, why);
    Err(format!("{name}: {why}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// A browser on the screen: which ids are on the page, how its switch answers, the dialog and what it got.
    #[derive(Default)]
    struct Fake {
        /// the browser has an address bar to type the page into
        address_bar: bool,
        /// what was typed into it and sent
        opened: Option<String>,
        page: bool,
        dev_on: bool,
        /// Chrome's switch takes the Toggle pattern; Brave's answers none and needs the mouse
        switch_answers: bool,
        clicks: usize,
        dialog_opens: bool,
        dialog_open: bool,
        has_folder_field: bool,
        typed: HashMap<i32, String>,
        pressed_select: bool,
    }

    const DEV: Control = Control(1);
    const LOAD: Control = Control(2);
    const DIALOG: Control = Control(3);
    const FIELD: Control = Control(4);
    const SELECT: Control = Control(5);

    impl Screen for Fake {
        fn open(&mut self, url: &str, _: Duration) -> bool {
            if self.address_bar {
                self.opened = Some(url.to_string());
            }
            self.address_bar
        }
        fn find(&mut self, id: &str, _: Duration) -> Option<Control> {
            let shown = self.page && self.opened.is_some();
            match id {
                "devMode" if shown => Some(DEV),
                "loadUnpacked" if shown && self.dev_on => Some(LOAD),
                _ => None,
            }
        }
        fn switch(&mut self, c: Control) -> bool {
            if c == DEV && self.switch_answers {
                self.dev_on = !self.dev_on;
            }
            c == DEV
        }
        fn press(&mut self, c: Control) -> bool {
            if c == LOAD {
                self.dialog_open = self.dialog_opens;
            }
            c == LOAD
        }
        fn click(&mut self, c: Control) -> bool {
            self.clicks += 1;
            if c == DEV {
                self.dev_on = !self.dev_on;
            }
            true
        }
        fn dialog(&mut self, _: Duration) -> Option<Control> {
            self.dialog_open.then_some(DIALOG)
        }
        fn dialog_control(&mut self, _: Control, class: &str, id: i32) -> Option<Control> {
            match (class, id) {
                ("Edit", 1152) if self.has_folder_field => Some(FIELD),
                ("Button", 1) => Some(SELECT),
                _ => None,
            }
        }
        fn set_text(&mut self, c: Control, text: &str) -> bool {
            self.typed.insert(if c == FIELD { 1152 } else { -1 }, text.to_string());
            true
        }
        fn click_button(&mut self, c: Control) -> bool {
            self.pressed_select = c == SELECT;
            self.dialog_open = false;
            true
        }
    }

    fn chrome() -> Fake {
        Fake { address_bar: true, page: true, switch_answers: true, dialog_opens: true, has_folder_field: true, ..Default::default() }
    }

    const WAITS: Waits = Waits { page: Duration::ZERO, button: Duration::ZERO, dialog: Duration::ZERO };

    fn run(screen: &mut Fake) -> (Result<(), String>, Vec<(String, bool)>) {
        let mut steps = Vec::new();
        let r = load(screen, "chrome://extensions", Path::new(r"C:\Users\t\AppData\Local\Daimo\browser-extension"), WAITS, |name, ok, _| steps.push((name.to_string(), ok)));
        (r, steps)
    }

    /// Chrome: the switch takes its pattern, the dialog gets the folder and «Select Folder» is pressed, no mouse.
    #[test]
    fn chrome_is_set_up_by_its_own_controls_without_the_mouse() {
        let mut s = chrome();
        let (r, steps) = run(&mut s);
        assert_eq!(r, Ok(()));
        assert_eq!(s.clicks, 0, "no mouse where the pattern works");
        assert_eq!(s.typed.get(&1152).map(String::as_str), Some(r"C:\Users\t\AppData\Local\Daimo\browser-extension"));
        assert!(s.pressed_select);
        let names: Vec<&str> = steps.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(s.opened.as_deref(), Some("chrome://extensions"), "Chrome opens no page of its own from the command line: it is typed");
        assert_eq!(names, ["auto_open", "auto_page", "auto_dev_mode", "auto_load_button", "auto_dialog", "auto_folder", "auto_selected"]);
        assert!(steps.iter().all(|(_, ok)| *ok), "{steps:?}");
    }

    /// Brave: its switch answers no pattern, so it is clicked once with the mouse, and the rest goes as in Chrome.
    #[test]
    fn brave_s_switch_is_clicked_when_its_pattern_does_nothing() {
        let mut s = Fake { switch_answers: false, ..chrome() };
        let (r, _) = run(&mut s);
        assert_eq!(r, Ok(()));
        assert_eq!(s.clicks, 1);
        assert!(s.pressed_select);
    }

    /// Developer mode already on: the switch is left alone (a press would turn it off).
    #[test]
    fn developer_mode_already_on_is_left_alone() {
        let mut s = Fake { dev_on: true, ..chrome() };
        let (r, steps) = run(&mut s);
        assert_eq!(r, Ok(()));
        assert!(s.dev_on, "still on");
        assert_eq!(s.clicks, 0);
        assert!(steps.iter().any(|(n, ok)| n == "auto_dev_mode" && *ok));
    }

    /// Each failure stops at its step and says which: no address bar, no page, a switch nothing turns on, no dialog, no folder field.
    #[test]
    fn each_failure_names_its_step() {
        let cases: [(Fake, &str); 5] = [
            (Fake { address_bar: false, ..chrome() }, "auto_open"),
            (Fake { page: false, ..chrome() }, "auto_page"),
            (Fake { switch_answers: false, ..chrome() }, ""),
            (Fake { dialog_opens: false, ..chrome() }, "auto_dialog"),
            (Fake { has_folder_field: false, ..chrome() }, "auto_folder"),
        ];
        for (mut s, failing) in cases {
            if failing.is_empty() {
                continue;
            }
            let (r, steps) = run(&mut s);
            let why = r.unwrap_err();
            assert!(why.starts_with(failing), "{failing}: {why}");
            assert_eq!(steps.last(), Some(&(failing.to_string(), false)), "{failing}: {steps:?}");
            assert!(!s.pressed_select, "{failing}: nothing chosen after a failure");
        }
    }

    /// A switch neither its pattern nor the mouse turns on fails at the switch, and the mouse tried once only.
    #[test]
    fn a_switch_that_stays_off_fails_after_one_click() {
        struct Stuck(Fake);
        impl Screen for Stuck {
            fn open(&mut self, u: &str, w: Duration) -> bool { self.0.open(u, w) }
            fn find(&mut self, id: &str, w: Duration) -> Option<Control> { self.0.find(id, w) }
            fn switch(&mut self, _: Control) -> bool { true }
            fn press(&mut self, c: Control) -> bool { self.0.press(c) }
            fn click(&mut self, _: Control) -> bool { self.0.clicks += 1; true }
            fn dialog(&mut self, w: Duration) -> Option<Control> { self.0.dialog(w) }
            fn dialog_control(&mut self, d: Control, c: &str, id: i32) -> Option<Control> { self.0.dialog_control(d, c, id) }
            fn set_text(&mut self, c: Control, t: &str) -> bool { self.0.set_text(c, t) }
            fn click_button(&mut self, c: Control) -> bool { self.0.click_button(c) }
        }
        let mut s = Stuck(chrome());
        let mut steps = Vec::new();
        let r = load(&mut s, "chrome://extensions", Path::new("x"), WAITS, |n, ok, _| steps.push((n.to_string(), ok)));
        assert!(r.unwrap_err().starts_with("auto_dev_mode"));
        assert_eq!(s.0.clicks, 1);
        assert_eq!(steps.last(), Some(&("auto_dev_mode".to_string(), false)));
    }
}

/// The real screen on a throwaway profile of each Chromium browser here: run by hand, since it opens windows.
/// `cargo test -p app --bin daimo-core live_ -- --ignored --nocapture`
#[cfg(all(test, windows))]
mod live {
    use super::*;

    fn run_in(exe: &Path, page: &str) -> Result<(), String> {
        let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../browser-extension");
        let d = tempfile::tempdir().unwrap();
        let (profile, folder) = (d.path().join("profile"), d.path().join("browser-extension"));
        crate::extension::sync(&shipped, &folder).unwrap();
        let id = crate::extension::id_of(&folder).unwrap();
        let args = |url: &str| vec![format!("--user-data-dir={}", profile.display()), "--no-first-run".into(), "--no-default-browser-check".into(), url.to_string()];
        let mut main = spawn::command(exe).args(args("about:blank")).spawn().unwrap();
        std::thread::sleep(Duration::from_secs(5));
        // as Daimo does: a blank tab asked of the browser already running, the page typed into it
        let _ = spawn::command(exe).args(args("about:blank")).spawn().unwrap().wait();
        let name = exe.file_name().unwrap().to_string_lossy().to_string();
        let mut screen = UiaScreen::new(&name)?;
        let waits = Waits { page: Duration::from_secs(20), button: Duration::from_secs(4), dialog: Duration::from_secs(10) };
        let r = load(&mut screen, page, &folder, waits, |n, ok, why| println!("  {n} {ok} {why}"))
            .and_then(|_| screen.find_named("Daimo", Duration::from_secs(10)).map(|_| ()).ok_or_else(|| "no card of the extension".to_string()));
        let _ = main.kill();
        std::thread::sleep(Duration::from_secs(2));
        r
    }

    #[test]
    #[ignore = "opens browser windows on throwaway profiles: run by hand"]
    fn live_each_chromium_browser_here_loads_the_extension() {
        let browsers = [
            (r"C:\Program Files\Google\Chrome\Application\chrome.exe", "chrome://extensions/"),
            (r"C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe", "brave://extensions/"),
        ];
        let mut failed = Vec::new();
        for (exe, page) in browsers.iter().filter(|(e, _)| Path::new(e).is_file()) {
            println!("{exe}");
            if let Err(why) = run_in(Path::new(exe), page) {
                failed.push(format!("{exe}: {why}"));
            }
        }
        assert!(failed.is_empty(), "{failed:?}");
    }
}
