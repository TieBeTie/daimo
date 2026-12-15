#[cfg(test)]
mod tests {
    #[test]
    fn browser_acknowledgements_use_the_shared_event_contract() {
        let d=tempfile::tempdir().unwrap();
        let event=serde_json::json!({"id":"r1","source":"browser","status":"ready","target":"https://example.com"});
        super::save_event(d.path(),&event).unwrap();
        assert!(d.path().join("command-event-r1.json").is_file());
        let bad=serde_json::json!({"id":"../secret","source":"browser","status":"ready"});
        assert!(super::save_event(d.path(),&bad).is_err());
    }
    #[test]
    fn the_browser_reports_starting_before_it_reports_ready() {
        let d = tempfile::tempdir().unwrap();
        let mut event = serde_json::json!({"id":"r1","source":"browser","status":"opening"});
        super::save_event(d.path(), &event).unwrap();
        let path = d.path().join("command-event-r1.json");
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&std::fs::read(&path).unwrap()).unwrap()["status"], "opening");
        event["status"] = "ready".into();
        super::save_event(d.path(), &event).unwrap();
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&std::fs::read(path).unwrap()).unwrap()["status"], "ready");
    }
    #[test]
    fn ignores_web_results_after_the_request_is_cancelled() {
        let d = tempfile::tempdir().unwrap();
        let event = serde_json::json!({"id":"r2","source":"browser","status":"ready","kind":"web_fetch","data":{"content":"example"}});
        let path = d.path().join("command-event-r2.json");
        let lease = d.path().join("browser-web-live-r2.json");
        super::save_event(d.path(), &event).unwrap();
        assert!(!path.exists());
        std::fs::write(lease, "{}").unwrap();
        super::save_event(d.path(), &event).unwrap();
        assert!(path.exists());
    }

    /// Vivaldi and Opera say «chrome» from their page script (2026-12-03): the processes above the host name the
    /// browser; what the script says is the fallback, any browser on Chromium of the table.
    #[test]
    fn the_browser_is_the_one_above_the_host_then_the_one_the_script_names() {
        assert_eq!(super::browser_of(Some("chrome"), &["cmd.exe", "vivaldi.exe"]), Some("vivaldi"));
        assert_eq!(super::browser_of(Some("chrome"), &["cmd.exe", "opera.exe"]), Some("opera"));
        assert_eq!(super::browser_of(Some("brave"), &[] as &[&str]), Some("brave"));
        assert_eq!(super::browser_of(Some("yandex"), &["cmd.exe"]), Some("yandex"));
        assert_eq!(super::browser_of(Some("firefox"), &["cmd.exe"]), None, "no extension in Firefox");
        assert_eq!(super::browser_of(None, &["cmd.exe", "explorer.exe"]), None);
    }

    /// The chain is read from the processes of Windows: a test runs under cargo, which is above it.
    #[cfg(windows)]
    #[test]
    fn the_processes_above_are_read_nearest_first() {
        let above = super::processes_above();
        assert!(above.iter().any(|e| e.eq_ignore_ascii_case("cargo.exe")), "{above:?}");
    }

    #[test]
    fn reads_little_endian_frames_and_rejects_oversize() {
        let mut input = std::io::Cursor::new([3,0,0,0,b'a',b'b',b'c']);
        assert_eq!(super::read_frame(&mut input).unwrap(), Some(b"abc".to_vec()));
        let mut oversized = std::io::Cursor::new((2_000_000u32).to_le_bytes());
        assert!(super::read_frame(&mut oversized).is_err());
    }
}
use std::io::{self, Read, Write};

// the one place the program keeps its own data, the same as daimo-core's
mod state;
// the browsers Daimo knows, the same table as daimo-core's
mod browsers;

/// The browser that started this host: the nearest browser on Chromium among the processes above it, else the one its
/// script names (`said`), when that is one on Chromium.
fn browser_of<S: AsRef<str>>(said: Option<&str>, above: &[S]) -> Option<&'static str> {
    browsers::of_processes(above).or_else(|| browsers::by_name(said?).filter(|b| b.chromium).map(|b| b.name))
}

/// The programs of the processes above this one, the nearest first (at most a few: the browser starts the host
/// through cmd.exe).
#[cfg(windows)]
fn processes_above() -> Vec<String> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    let mut parent = std::collections::HashMap::new();
    // SAFETY: the snapshot is read with an entry of its own size and closed after
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return Vec::new();
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry) != 0;
        while more {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            parent.insert(entry.th32ProcessID, (entry.th32ParentProcessID, String::from_utf16_lossy(&entry.szExeFile[..len])));
            more = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
    }
    let mut chain = Vec::new();
    let mut pid = std::process::id();
    while let Some((up, _)) = parent.get(&pid) {
        let Some((_, exe)) = parent.get(up) else { break };
        chain.push(exe.clone());
        if chain.len() >= 8 || *up == pid {
            break;
        }
        pid = *up;
    }
    chain
}

#[cfg(not(windows))]
fn processes_above() -> Vec<String> {
    Vec::new()
}

fn save_event(dir: &std::path::Path, event: &serde_json::Value) -> io::Result<()> {
    let id=event["id"].as_str().unwrap_or_default();
    if id.is_empty() || !id.chars().all(|c|c.is_ascii_alphanumeric()||c=='-')
        || event["source"]!="browser" || !matches!(event["status"].as_str(),Some("opening"|"ready"|"error")) {
        return Err(io::Error::new(io::ErrorKind::InvalidData,"invalid command event"));
    }
    let path = dir.join(format!("command-event-{id}.json"));
    let web = matches!(event["kind"].as_str(), Some("web_search" | "web_fetch"));
    let lease = dir.join(format!("browser-web-live-{id}.json"));
    if !web || lease.is_file() {
        std::fs::write(&path, serde_json::to_vec(event)?)?;
        if web && !lease.is_file() { let _ = std::fs::remove_file(path); }
    }
    Ok(())
}

fn read_frame(input: &mut impl Read) -> io::Result<Option<Vec<u8>>> {
    let mut header = [0u8; 4];
    match input.read_exact(&mut header) {
        Ok(()) => {},
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_le_bytes(header) as usize;
    if len > 1_000_000 { return Err(io::Error::new(io::ErrorKind::InvalidData, "frame too large")); }
    let mut data = vec![0; len];
    input.read_exact(&mut data)?;
    Ok(Some(data))
}

fn main() -> io::Result<()> {
    let Some(data) = read_frame(&mut io::stdin().lock())? else { return Ok(()) };
    let value: serde_json::Value = serde_json::from_slice(&data)?;
    let Some(browser) = browser_of(value["browser"].as_str(), &processes_above()) else {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "unknown browser"));
    };
    let dir = state::state_dir();
    std::fs::create_dir_all(&dir)?;
    let reply = if value["poll"] == true {
        let paths = ["open", "web"].map(|kind| dir.join(format!("browser-{kind}-{browser}.json")));
        let start = std::time::Instant::now();
        let mut command = None;
        'poll: while start.elapsed() < std::time::Duration::from_secs(20) {
            for path in &paths {
                let Ok(bytes) = std::fs::read(path) else { continue };
                let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else { continue };
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
                if std::fs::remove_file(path).is_ok() && value["deadline"].as_u64().unwrap_or(0) > now {
                    command = Some(value);
                    break 'poll;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        serde_json::to_vec(&serde_json::json!({"command":command}))?
    } else if value.get("event").is_some() {
        save_event(&dir,&value["event"])?;
        b"{\"ok\":true}".to_vec()
    } else {
        std::fs::write(dir.join(format!("browser-{browser}.json")),serde_json::to_vec(&value)?)?;
        b"{\"ok\":true}".to_vec()
    };
    let mut out = io::stdout().lock();
    out.write_all(&(reply.len() as u32).to_le_bytes())?;
    out.write_all(&reply)?;
    out.flush()
}
