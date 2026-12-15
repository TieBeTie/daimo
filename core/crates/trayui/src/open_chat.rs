//! «Open the chat», asked of a running Daimo by its launcher (a click on its shortcut): a named event of Windows that
//! the running Daimo waits on. Shared by tutor-core, which listens, and tutor-setup, which asks.

/// The event of the person's own session (Local\): another user's Daimo on the same computer is not woken.
pub const EVENT: &str = "Local\\Daimo.OpenChat";

/// Asks the Daimo that listens on `name` to open its chat. False when none listens (none runs, or an older version).
pub fn ask(name: &str) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenEventW, SetEvent, EVENT_MODIFY_STATE};
    let wide = wide(name);
    // the event exists only while a Daimo that listens runs
    let event = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, wide.as_ptr()) };
    if event.is_null() {
        return false;
    }
    let set = unsafe { SetEvent(event) } != 0;
    unsafe { CloseHandle(event) };
    set
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Calls `on` each time the event `name` is asked for, on a thread of its own. False when Windows gave no event.
pub fn listen(name: &str, on: impl Fn() + Send + 'static) -> bool {
    use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject, INFINITE};
    use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
    let wide = wide(name);
    // auto-reset: one wake for each ask; kept open for the life of the process
    let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, wide.as_ptr()) };
    if event.is_null() {
        return false;
    }
    let event = event as usize; // a handle of this process, valid on any of its threads
    std::thread::Builder::new()
        .name("open-chat".into())
        .spawn(move || loop {
            if unsafe { WaitForSingleObject(event as _, INFINITE) } != WAIT_OBJECT_0 {
                return;
            }
            on();
        })
        .is_ok()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    fn unique(what: &str) -> String {
        format!("Local\\Daimo.Test.{what}.{}", std::process::id())
    }

    #[test]
    fn a_click_on_the_shortcut_reaches_the_running_daimo_each_time() {
        let name = unique("reaches");
        let (tx, rx) = mpsc::channel();
        assert!(listen(&name, move || tx.send(()).unwrap()), "the running Daimo listens");
        for click in 1..=2 {
            assert!(ask(&name), "click {click}: a Daimo listens");
            rx.recv_timeout(Duration::from_secs(2)).unwrap_or_else(|_| panic!("click {click} opened no chat"));
        }
    }

    #[test]
    fn with_no_daimo_running_the_ask_says_so() {
        assert!(!ask(&unique("nobody")), "nobody listens: the launcher starts Daimo instead");
    }
}
