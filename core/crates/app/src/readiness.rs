use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// The same acknowledgement for a loaded browser tab, editor, note or canvas card.
pub struct Request {
    pub id: String,
    source: String,
    dir: PathBuf,
    queues: std::sync::Mutex<Vec<PathBuf>>,
    /// when the command was made: each status is logged with its milliseconds since then
    born: Instant,
}

impl Request {
    pub fn new(dir: &Path, source: &str) -> Self {
        Self { id: format!("{}-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)), source: source.into(), dir: dir.into(), queues:std::sync::Mutex::new(Vec::new()), born: Instant::now() }
    }
    pub fn write(&self,path:&Path,message:serde_json::Value)->std::io::Result<()> {
        let tmp=path.with_extension(format!("{}.tmp",self.id));
        std::fs::write(&tmp,serde_json::to_vec(&message)?)?;
        if let Err(error)=std::fs::rename(&tmp,path) {let _=std::fs::remove_file(&tmp);return Err(error);}
        self.queues.lock().unwrap().push(path.into());
        Ok(())
    }
    pub fn event_path(&self) -> PathBuf { self.dir.join(format!("command-event-{}.json", self.id)) }
    pub fn wait(&self, timeout: Duration, cancelled: &dyn Fn() -> bool) -> Result<(), String> {
        self.wait_event(timeout, cancelled).map(|_| ())
    }
    /// Waits for ready: before the program takes the command («opening») at most `ack` (no answer at all: its plugin
    /// is missing), once it has taken it at most `open` more, however slowly it starts.
    pub fn wait_opening(&self, ack: Duration, open: Duration, cancelled: &dyn Fn() -> bool) -> Result<serde_json::Value, String> {
        self.wait_opening_with(ack, open, cancelled, &mut || {})
    }
    /// The same, and `on_opening` runs once when the program takes the command: its window is there from then.
    pub fn wait_opening_with(&self, ack: Duration, open: Duration, cancelled: &dyn Fn() -> bool, on_opening: &mut dyn FnMut()) -> Result<serde_json::Value, String> {
        self.wait_watching(ack, open, cancelled, &|| false, on_opening)
    }
    /// The same, and `window_up` (looked at a few times a second) tells that the window of a program Daimo started has
    /// come up: that is its «opening» too, for any program, while its plugin still wakes (one way for all plugins).
    pub fn wait_watching(&self, ack: Duration, open: Duration, cancelled: &dyn Fn() -> bool, window_up: &dyn Fn() -> bool, on_opening: &mut dyn FnMut()) -> Result<serde_json::Value, String> {
        let start = Instant::now();
        let mut taken: Option<Instant> = None;
        let mut turn: u32 = 0;
        loop {
            if cancelled() { return Err("command cancelled".into()); }
            turn = turn.wrapping_add(1);
            // a few times a second, and once more before giving up on a silent program
            let last_look = taken.is_none() && start.elapsed() >= ack;
            if taken.is_none() && (turn % 20 == 1 || last_look) && window_up() {
                self.log_status("window");
                taken = Some(Instant::now());
                on_opening();
            }
            if let Ok(text) = std::fs::read(self.event_path()) {
                if let Ok(event) = serde_json::from_slice::<serde_json::Value>(&text) {
                    if event["id"] == self.id && event["source"] == self.source {
                        match event["status"].as_str() {
                            Some("ready") => { self.log_status("ready"); return Ok(event); }
                            Some("error") => { self.log_status("error"); return Err(event["reason"].as_str().unwrap_or("application rejected the command").into()); }
                            Some("opening") if taken.is_none() => { self.log_status("opening"); taken = Some(Instant::now()); on_opening(); }
                            _ => {},
                        }
                    }
                }
            }
            match taken {
                Some(t) if t.elapsed() >= open => return Err(format!("{} opening timeout: the program took command {} but did not finish opening", self.source, self.id)),
                None if start.elapsed() >= ack => {
                    self.log_status("silent");
                    // the sentence goes on with no window shown: an error the author must see, not only a timing
                    crate::journal::command_error(&format!("goto {} {}", self.source, self.id), "the speech began before the window was ready: the program never answered");
                    return Err(format!("{} readiness timeout: plugin did not confirm command {}", self.source, self.id)) }
                _ => {}
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    pub fn wait_event(&self, timeout: Duration, cancelled: &dyn Fn() -> bool) -> Result<serde_json::Value, String> {
        let start = Instant::now();
        let mut opening = false;
        loop {
            if cancelled() { return Err("command cancelled".into()); }
            if let Ok(text) = std::fs::read(self.event_path()) {
                if let Ok(event) = serde_json::from_slice::<serde_json::Value>(&text) {
                    if event["id"] == self.id && event["source"] == self.source {
                        match event["status"].as_str() {
                            Some("ready") => { self.log_status("ready"); return Ok(event); }
                            Some("error") => { self.log_status("error"); return Err(event["reason"].as_str().unwrap_or("application rejected the command").into()); }
                            Some("opening") if !opening => { self.log_status("opening"); opening = true; }
                            _ => {},
                        }
                    }
                }
            }
            if start.elapsed() >= timeout { return Err(format!("{} readiness timeout: plugin did not confirm command {}", self.source, self.id)); }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Every status of every program, with its milliseconds since the command (2026-12-02: the ready of Brave came
    /// 5 s after the speech had begun; the log and the journal now show each step of each command).
    fn log_status(&self, status: &str) {
        let ms = self.born.elapsed().as_millis() as u64;
        crate::log::say_log("ready", &format!("{} {}: {status} after {ms} ms", self.source, self.id));
        // the status is also the name of its yes, so that it stays under share = numbers (journal::kept)
        let mut fields = serde_json::json!({"source": self.source, "status": status, "ms": ms});
        fields[format!("is_{status}")] = serde_json::json!(true);
        crate::journal::jlog("readiness", fields);
    }
}
impl Drop for Request {
    fn drop(&mut self) {
        for path in self.queues.lock().unwrap().iter() {
            if let Ok(bytes)=std::fs::read(path) {
                if let Ok(value)=serde_json::from_slice::<serde_json::Value>(&bytes) {
                    if value["requestId"]==self.id {let _=std::fs::remove_file(path);}
                }
            }
        }
        let _ = std::fs::remove_file(self.event_path());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_matching_ready_event_releases_a_request() {
        let d = tempfile::tempdir().unwrap();
        let request = Request::new(d.path(), "obsidian");
        std::fs::write(request.event_path(), r#"{"id":"old","source":"obsidian","status":"ready"}"#).unwrap();
        assert!(request.wait(std::time::Duration::from_millis(15), &|| false).unwrap_err().contains("timeout"));
        std::fs::write(request.event_path(), serde_json::json!({"id":request.id,"source":"obsidian","status":"ready"}).to_string()).unwrap();
        assert!(request.wait(std::time::Duration::from_secs(1), &|| false).is_ok());
    }
    /// A program that took the command («opening») is waited for until it is ready, however long it starts (Obsidian
    /// started from closed took 25 s, 2026-12-02); one that never answers is a missing plugin after `ack`.
    #[test]
    fn an_acknowledged_command_is_waited_for_until_it_opens() {
        let d = tempfile::tempdir().unwrap();
        let r = Request::new(d.path(), "obsidian");
        let (event, id) = (r.event_path(), r.id.clone());
        std::fs::write(&event, serde_json::json!({"id": id, "source": "obsidian", "status": "opening"}).to_string()).unwrap();
        let later = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            std::fs::write(&event, serde_json::json!({"id": id, "source": "obsidian", "status": "ready"}).to_string()).unwrap();
        });
        assert!(r.wait_opening(Duration::from_millis(50), Duration::from_secs(5), &|| false).is_ok(), "ready long after ack");
        later.join().unwrap();
        let silent = Request::new(d.path(), "browser");
        assert!(silent.wait_opening(Duration::from_millis(50), Duration::from_secs(5), &|| false).unwrap_err().contains("readiness timeout"));
        let stuck = Request::new(d.path(), "browser");
        std::fs::write(stuck.event_path(), serde_json::json!({"id": stuck.id, "source": "browser", "status": "opening"}).to_string()).unwrap();
        assert!(stuck.wait_opening(Duration::from_millis(20), Duration::from_millis(80), &|| false).unwrap_err().contains("opening timeout"));
    }

    /// A program Daimo started has no plugin awake yet: Cursor started cold activated its extension 34 s after the goto,
    /// and Daimo had given up at 15 s and taken the command away (2026-12-02). Its window coming up is the program's
    /// «opening» for any program, a plugin of anyone's included; then ready is waited for however long the plugin wakes.
    #[test]
    fn the_window_of_a_program_started_cold_is_its_opening() {
        let d = tempfile::tempdir().unwrap();
        let r = Request::new(d.path(), "cursor");
        let (event, id) = (r.event_path(), r.id.clone());
        let started = std::time::Instant::now();
        let window_up = move || started.elapsed() >= Duration::from_millis(30);
        let later = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            std::fs::write(&event, serde_json::json!({"id": id, "source": "cursor", "status": "ready"}).to_string()).unwrap();
        });
        let mut opened = 0;
        assert!(r.wait_watching(Duration::from_millis(100), Duration::MAX, &|| false, &window_up, &mut || opened += 1).is_ok(),
            "the window came up within ack: ready is waited for past it");
        assert_eq!(opened, 1, "the window's coming up is the opening, once");
        later.join().unwrap();
        let none = Request::new(d.path(), "cursor");
        assert!(none.wait_watching(Duration::from_millis(50), Duration::MAX, &|| false, &|| false, &mut || {}).unwrap_err().contains("readiness timeout"),
            "no window, no answer: the plugin is missing");
    }

    #[test]
    fn errors_and_cancellation_are_not_readiness() {
        let d = tempfile::tempdir().unwrap();
        let r = Request::new(d.path(), "cursor");
        std::fs::write(r.event_path(), serde_json::json!({"id":r.id,"source":"cursor","status":"error","reason":"no such line"}).to_string()).unwrap();
        assert_eq!(r.wait(std::time::Duration::from_secs(1), &|| false).unwrap_err(), "no such line");
        assert!(r.wait(std::time::Duration::from_secs(1), &|| true).unwrap_err().contains("cancelled"));
    }
    #[test]
    fn cancelling_a_request_removes_only_its_own_pending_command() {
        let d=tempfile::tempdir().unwrap();let queue=d.path().join("cursor-goto.json");
        {
            let r=Request::new(d.path(),"cursor");
            r.write(&queue,serde_json::json!({"requestId":r.id,"path":"a.py"})).unwrap();
        }
        assert!(!queue.exists());
        {
            let r=Request::new(d.path(),"cursor");
            r.write(&queue,serde_json::json!({"requestId":r.id})).unwrap();
            std::fs::write(&queue,r#"{"requestId":"newer"}"#).unwrap();
        }
        assert!(queue.exists(),"do not remove a newer command");
    }
}
