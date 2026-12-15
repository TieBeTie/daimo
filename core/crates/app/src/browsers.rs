//! The browsers Daimo knows, in one table that tutor-core and tutor-browser-host both read (this file needs nothing of
//! either). A browser on Chromium takes Daimo's unpacked extension and its native messaging host; Firefox opens links
//! only (an unsigned extension stays in Firefox's release only until the browser closes).
//!
//! Sources of the rows: the ProgIds are the keys these browsers write under HKEY_CLASSES_ROOT (Vivaldi's
//! «VivaldiHTM.<hash>», Vivaldi forum, «Betterbird/Vivaldi/Links»; Opera's «OperaStable», Winhelponline, «Change
//! Default Apps and File Association via Command-line»). Yandex's ProgId (`YandexHTML`), its user data folder, its
//! program (`browser.exe`) and its key of native messaging hosts are not confirmed by a source or a machine at hand
//! (2026-12-03), nor is the end of its window titles, which is left unknown.

/// The folder a user data folder is under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Base {
    /// %LOCALAPPDATA%
    Local,
    /// %APPDATA%
    Roaming,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Browser {
    /// its name in the config, the grammar and the state files
    pub name: &'static str,
    /// its name as the person knows it
    pub label: &'static str,
    /// the part of its window titles that names it; None where it is not known
    pub title: Option<&'static str>,
    /// the ProgId of its https link, or the start of one that goes on with `-` or `.` and a hash
    pub prog_id: &'static str,
    /// its folder of user data, where `Local State` and the profiles are
    pub user_data: Option<(Base, &'static str)>,
    /// the program of its processes
    pub exe: &'static str,
    /// on Chromium: it takes the extension
    pub chromium: bool,
    /// the scheme of its own pages, as in <scheme>://extensions
    pub scheme: &'static str,
}

pub const BROWSERS: [Browser; 7] = [
    Browser { name: "brave", label: "Brave", title: Some(" - Brave"), prog_id: "BraveHTML", user_data: Some((Base::Local, r"BraveSoftware\Brave-Browser\User Data")), exe: "brave.exe", chromium: true, scheme: "brave" },
    Browser { name: "chrome", label: "Google Chrome", title: Some(" - Google Chrome"), prog_id: "ChromeHTML", user_data: Some((Base::Local, r"Google\Chrome\User Data")), exe: "chrome.exe", chromium: true, scheme: "chrome" },
    Browser { name: "edge", label: "Microsoft Edge", title: Some("Edge"), prog_id: "MSEdgeHTM", user_data: Some((Base::Local, r"Microsoft\Edge\User Data")), exe: "msedge.exe", chromium: true, scheme: "edge" },
    Browser { name: "vivaldi", label: "Vivaldi", title: Some(" - Vivaldi"), prog_id: "VivaldiHTM", user_data: Some((Base::Local, r"Vivaldi\User Data")), exe: "vivaldi.exe", chromium: true, scheme: "vivaldi" },
    Browser { name: "opera", label: "Opera", title: Some(" - Opera"), prog_id: "OperaStable", user_data: Some((Base::Roaming, r"Opera Software\Opera Stable")), exe: "opera.exe", chromium: true, scheme: "opera" },
    Browser { name: "yandex", label: "Yandex Browser", title: None, prog_id: "YandexHTML", user_data: Some((Base::Local, r"Yandex\YandexBrowser\User Data")), exe: "browser.exe", chromium: true, scheme: "browser" },
    Browser { name: "firefox", label: "Firefox", title: Some("Mozilla Firefox"), prog_id: "FirefoxURL", user_data: None, exe: "firefox.exe", chromium: false, scheme: "about" },
];

/// The names of the table, in its order.
pub const NAMES: [&str; BROWSERS.len()] = {
    let mut names = [""; BROWSERS.len()];
    let mut i = 0;
    while i < BROWSERS.len() {
        names[i] = BROWSERS[i].name;
        i += 1;
    }
    names
};

pub fn by_name(name: &str) -> Option<&'static Browser> {
    BROWSERS.iter().find(|b| b.name == name)
}

/// The browser of a ProgId: the whole of it, or its start followed by `-` or `.` and a hash.
pub fn by_prog_id(prog_id: &str) -> Option<&'static Browser> {
    BROWSERS.iter().find(|b| {
        prog_id == b.prog_id || prog_id.strip_prefix(b.prog_id).is_some_and(|rest| rest.starts_with('-') || rest.starts_with('.'))
    })
}

/// The browser on Chromium among the programs of a chain of processes, the nearest first: the host of native
/// messaging is started by the browser, on Windows through cmd.exe (Chrome for Developers, «Native messaging»), so the
/// browser that speaks is known from the processes, not from what its page script guesses (Vivaldi and Opera say
/// they are Chrome).
pub fn of_processes<S: AsRef<str>>(exes: &[S]) -> Option<&'static str> {
    exes.iter().find_map(|exe| {
        let exe = exe.as_ref().rsplit(['\\', '/']).next().unwrap_or_default().to_lowercase();
        BROWSERS.iter().find(|b| b.chromium && b.exe == exe).map(|b| b.name)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The host learns its browser from the processes above it (2026-12-03: Vivaldi and Opera report «chrome»).
    #[test]
    fn the_browser_is_the_nearest_chromium_program_above_the_host() {
        assert_eq!(of_processes(&["cmd.exe", "vivaldi.exe", "explorer.exe"]), Some("vivaldi"));
        assert_eq!(of_processes(&["cmd.exe", r"C:\Users\a\AppData\Local\Yandex\YandexBrowser\Application\browser.exe"]), Some("yandex"));
        assert_eq!(of_processes(&["CMD.EXE", "Opera.exe"]), Some("opera"));
        assert_eq!(of_processes(&["cmd.exe", "msedge.exe"]), Some("edge"));
        assert_eq!(of_processes(&["cmd.exe", "firefox.exe"]), None, "Firefox takes no extension");
        assert_eq!(of_processes(&["cmd.exe", "explorer.exe"]), None);
        assert_eq!(of_processes::<&str>(&[]), None);
    }

    #[test]
    fn every_browser_has_one_row_with_its_own_name_program_and_prog_id() {
        for (i, a) in BROWSERS.iter().enumerate() {
            for b in &BROWSERS[i + 1..] {
                assert!(a.name != b.name && a.exe != b.exe && a.prog_id != b.prog_id, "{} and {}", a.name, b.name);
            }
        }
        assert_eq!(NAMES.len(), BROWSERS.len());
        assert_eq!(by_name("opera").map(|b| b.label), Some("Opera"));
    }
}
