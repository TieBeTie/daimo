//! The journals of a tester sent to the author: each finished day of voice/sessions/<date>.jsonl, already cut to what
//! `share` lets the journal keep, goes once to the author's Google Apps Script (docs/log-receiver.gs), which puts it
//! in a private folder of the author's Drive. The address (`logs_url`) and the one code of the receiver (`invite`)
//! ship in the standard config of every build. What goes follows `share`: numbers until the person answers, text
//! only after «Всё с текстом», nothing after «Ничего». What was sent stays on the computer as it was.

use std::path::{Path, PathBuf};

/// The days not sent yet: journals of days before today (a day still being written waits for tomorrow), oldest first.
pub fn pending(dir: &Path, sent: &[String], today: &str) -> Vec<PathBuf> {
    let mut days: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    days.retain(|p| {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let Some(day) = name.strip_suffix(".jsonl") else { return false };
        is_day(day) && day < today && !sent.iter().any(|s| s == name)
    });
    days.sort();
    days
}

/// "2026-11-24": the journals are named by their day, other files of the folder are not journals.
fn is_day(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10 && b[4] == b'-' && b[7] == b'-' && b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

/// Whether the receiver takes a file of this name: the names of docs/log-receiver.gs, which answers «bad name» to any
/// other and is not changed from here. A day of the journal, the report of the computer, the notes of a day.
pub fn receivable(name: &str) -> bool {
    let day = |d: &str| is_day(d);
    name.strip_suffix(".jsonl").is_some_and(day)
        || name.strip_prefix("machine-").and_then(|r| r.strip_suffix(".json")).is_some_and(day)
        || name.strip_prefix("feedback-").and_then(|r| r.strip_suffix(".md")).is_some_and(day)
}

/// The notes of one day for the author, sent as `feedback-<day>.md`, the one name of notes the receiver takes: the
/// tester's feedback of that day (memory/feedback/feedback-<day>.md) and the complaint book of that day once it is
/// over (complaints/<day>.md). The complaint book went under its own name, which the receiver never took, and was
/// tried again at every round (2026-11-29). Both quote the talk, so they go only when the tester shares text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notes {
    pub name: String,
    /// the files it is made of, by the names they are marked sent with
    pub sources: Vec<(String, PathBuf)>,
}

impl Notes {
    /// The text sent: one file as it is; two, each under its own name.
    pub fn text(&self) -> Result<String, String> {
        let read = |path: &Path| std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()));
        match &self.sources[..] {
            [(_, one)] => read(one),
            all => {
                let mut text = String::new();
                for (name, path) in all {
                    text.push_str(&format!("# {name}\n\n{}\n\n", read(path)?.trim_end()));
                }
                Ok(text)
            }
        }
    }
}

/// The notes of the days not sent yet, oldest first: a day whose feedback or finished complaint book is not marked
/// sent. A day sent again carries both files, the receiver keeps the last copy of a name.
pub fn notes_pending(complaints: &Path, feedback: &Path, sent: &[String], today: &str, share: crate::journal::Share) -> Vec<Notes> {
    if share != crate::journal::Share::Text {
        return Vec::new();
    }
    let names = |dir: &Path| -> Vec<String> {
        std::fs::read_dir(dir).map(|rd| rd.filter_map(|e| e.ok()?.file_name().into_string().ok()).collect()).unwrap_or_default()
    };
    let book: Vec<String> = names(complaints).into_iter().filter_map(|n| n.strip_suffix(".md").filter(|d| is_day(d) && *d < today).map(str::to_string)).collect();
    let said: Vec<String> = names(feedback).into_iter().filter_map(|n| n.strip_prefix("feedback-")?.strip_suffix(".md").filter(|d| is_day(d)).map(str::to_string)).collect();
    let mut days: Vec<&String> = book.iter().chain(&said).collect();
    days.sort();
    days.dedup();
    let unsent = |name: &str| !sent.iter().any(|s| s == name);
    days.into_iter()
        .filter_map(|day| {
            let (f, c) = (format!("feedback-{day}.md"), format!("{day}.md"));
            let mut sources = Vec::new();
            if said.contains(day) {
                sources.push((f.clone(), feedback.join(&f)));
            }
            if book.contains(day) {
                sources.push((c.clone(), complaints.join(&c)));
            }
            sources.iter().any(|(n, _)| unsent(n)).then_some(Notes { name: f, sources })
        })
        .collect()
}

/// What goes to the author now: the answer of «Мастер» or of «Отзыв и отладка» (memory/welcome/upload-share.txt,
/// else the older share.txt), else `configured` (config.json share, numbers in the standard one). None: «Ничего»,
/// then nothing at all goes, not even the report of the computer.
pub fn consent(welcome: &Path, configured: crate::journal::Share) -> Option<crate::journal::Share> {
    let share = scope(welcome, configured);
    (share != crate::journal::Share::Off).then_some(share)
}

/// What the journal keeps and the uploader sends: the same choice as `consent`, «Ничего» included.
pub fn scope(welcome: &Path, configured: crate::journal::Share) -> crate::journal::Share {
    decision(&welcome.join("upload-share.txt")).or_else(|| decision(&welcome.join("share.txt"))).unwrap_or(configured)
}

pub fn decision(file: &Path) -> Option<crate::journal::Share> {
    use crate::journal::Share;
    match std::fs::read_to_string(file).ok()?.trim() {
        "text" => Some(Share::Text),
        "numbers" => Some(Share::Numbers),
        "off" => Some(Share::Off),
        _ => None,
    }
}

/// The receiver and its code from the config: both ship in every build. An empty value means «not set».
pub fn route(config: &serde_json::Value) -> Option<(String, String)> {
    let url = config["logs_url"].as_str()?.trim();
    let code = config["invite"].as_str()?.trim();
    (url.starts_with("https://") && !code.is_empty()).then(|| (url.to_owned(), code.to_owned()))
}

/// What the receiver takes: the code, the tester (the receiver's folder for them), the file's name and its text.
pub fn payload(invite: &str, who: &str, name: &str, text: &str) -> serde_json::Value {
    serde_json::json!({"code": invite, "who": who, "name": name, "text": text})
}

/// The tester's id, "t-" and eight hex digits: made once at random and kept, so one computer is one folder of the
/// author's Drive without asking the tester for anything. Says nothing of the person.
pub fn tester_id(file: &Path) -> String {
    if let Ok(id) = std::fs::read_to_string(file) {
        let id = id.trim().to_string();
        if id.starts_with("t-") && id.len() == 10 {
            return id;
        }
    }
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(&(nanos, std::process::id(), file), &mut h);
    let id = format!("t-{:08x}", std::hash::Hasher::finish(&h) as u32);
    let _ = std::fs::write(file, &id);
    id
}

/// The size of today's journal when it grew since `last` bytes were sent, None when there is nothing new (or no
/// journal yet). The receiver replaces the day's file, so today goes whole each time.
pub fn grown(dir: &Path, today: &str, last: u64) -> Option<u64> {
    let len = std::fs::metadata(dir.join(format!("{today}.jsonl"))).ok()?.len();
    (len != last).then_some(len)
}

/// One journal file to the receiver.
pub fn send_file(path: &Path, url: &str, invite: &str, who: &str) -> Result<(), String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
    let text = std::fs::read_to_string(path).map_err(|e| format!("{name}: {e}"))?;
    send(url, invite, who, &name, &text)
}

fn send(url: &str, invite: &str, who: &str, name: &str, text: &str) -> Result<(), String> {
    // a name the receiver refuses is not posted at all: it would be refused at every round
    if !receivable(name) {
        return Err(format!("{name}: not a name the receiver takes"));
    }
    let body = payload(invite, who, name, text).to_string();
    let reply = ureq::post(url).header("Content-Type", "application/json").send(&body).map_err(|e| format!("{name}: {e}"))?;
    let answer = reply.into_body().read_to_string().map_err(|e| format!("{name}: {e}"))?;
    let receipt: serde_json::Value = serde_json::from_str(&answer).map_err(|e| format!("{name}: invalid upload receipt: {e}"))?;
    if receipt["ok"] == true {
        Ok(())
    } else {
        Err(format!("{name}: upload rejected ({})", receipt["why"].as_str().unwrap_or("no reason provided")))
    }
}

fn journal_payload(text: &str, share: crate::journal::Share) -> Result<String, String> {
    use crate::journal::Share;
    if share == Share::Text {
        return Ok(text.to_owned());
    }
    let mut result = String::new();
    for line in text.lines() {
        // A writer may be appending the last record while we read.
        let Ok(event) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        let Some(mut metrics) = crate::journal::kept(share, event.clone()) else {
            return Err("upload consent is off".into());
        };
        for key in ["kind", "time", "engine_core"] {
            if let Some(value) = event.get(key) {
                metrics[key] = value.clone();
            }
        }
        result.push_str(&metrics.to_string());
        result.push('\n');
    }
    Ok(result)
}

/// `now`: what the person lets go at this moment, asked again before each file (the answer may change meanwhile).
type Now<'a> = &'a dyn Fn() -> Option<crate::journal::Share>;

fn send_journal(path: &Path, scope: crate::journal::Share, now: Now, url: &str, invite: &str, who: &str) -> Result<(), String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let text = std::fs::read_to_string(path).map_err(|e| format!("{name}: {e}"))?;
    if now() != Some(scope) {
        return Err("upload consent changed".into());
    }
    send(url, invite, who, &name, &journal_payload(&text, scope)?)
}

/// Sends the pending days and writes each sent one into `sent_file`, one name a line; stops at the first failure,
/// which is tried again at the next round.
fn send_pending(dir: &Path, sent_file: &Path, scope: crate::journal::Share, now: Now, url: &str, invite: &str, who: &str, today: &str) -> Result<usize, String> {
    let sent: Vec<String> = std::fs::read_to_string(sent_file).unwrap_or_default().lines().map(str::to_string).collect();
    let mut n = 0;
    for day in pending(dir, &sent, today) {
        let name = day.file_name().unwrap().to_string_lossy().to_string();
        send_journal(&day, scope, now, url, invite, who)?;
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(sent_file).map_err(|e| e.to_string())?;
        std::io::Write::write_all(&mut f, format!("{name}\n").as_bytes()).map_err(|e| e.to_string())?;
        n += 1;
    }
    Ok(n)
}

pub struct Worker {
    state: PathBuf,
    voice: PathBuf,
    sessions: PathBuf,
    welcome: PathBuf,
    url: String,
    invite: String,
    who: String,
    /// config.json share: what goes before the person answered
    configured: crate::journal::Share,
    current: Option<(String, crate::journal::Share, u64)>,
}

impl Worker {
    pub fn new(state: PathBuf, voice: PathBuf, sessions: PathBuf, welcome: PathBuf, url: String, invite: String, configured: crate::journal::Share) -> Self {
        let _ = std::fs::create_dir_all(&state);
        let who = tester_id(&state.join("tester-id.txt"));
        Self { state, voice, sessions, welcome, url, invite, who, configured, current: None }
    }

    pub fn run(&mut self, report: impl FnOnce() -> serde_json::Value) {
        use crate::journal::Share;
        use crate::log::say_log;
        let (welcome, configured) = (self.welcome.clone(), self.configured);
        let now = move || consent(&welcome, configured);
        let Some(scope) = now() else { return };
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let last = self.current.as_ref()
            .filter(|(day, share, _)| day == &today && *share == scope)
            .map_or(0, |(_, _, len)| *len);
        if let Some(length) = grown(&self.sessions, &today, last) {
            let path = self.sessions.join(format!("{today}.jsonl"));
            match send_journal(&path, scope, &now, &self.url, &self.invite, &self.who) {
                Ok(()) => {
                    if last == 0 {
                        say_log("logs", &format!("journal {today}: receiver confirmed delivery for {}", self.who));
                    }
                    self.current = Some((today.clone(), scope, length));
                }
                Err(error) => say_log("logs", &format!("journal {today}: {error}; will retry")),
            }
        }
        let sent = self.state.join(if scope == Share::Text { "logs-sent-text.txt" } else { "logs-sent-metrics.txt" });
        match send_pending(&self.sessions, &sent, scope, &now, &self.url, &self.invite, &self.who, &today) {
            Ok(0) => {}
            Ok(n) => say_log("logs", &format!("receiver confirmed delivery of {n} finished journals")),
            Err(error) => say_log("logs", &format!("{error}; will retry")),
        }
        let version = env!("CARGO_PKG_VERSION");
        let marker = self.state.join("machine-sent.txt");
        if now().is_some() && crate::machine::report_due(std::fs::read_to_string(&marker).ok().as_deref(), version) {
            let path = self.state.join(format!("machine-{today}.json"));
            let result = crate::welcome::save(&path, report().to_string().as_bytes()).map_err(|e| e.to_string())
                .and_then(|_| {
                    now().ok_or("upload consent is off")?;
                    send_file(&path, &self.url, &self.invite, &self.who)
                })
                .and_then(|_| crate::welcome::save(&marker, version.as_bytes()).map_err(|e| e.to_string()));
            match result {
                Ok(()) => say_log("logs", "receiver confirmed delivery of the technical report"),
                Err(error) => say_log("logs", &format!("technical report: {error}; will retry")),
            }
        }
        if now() != Some(Share::Text) {
            return;
        }
        let feedback = self.welcome.with_file_name("feedback");
        let done: Vec<String> = std::fs::read_to_string(&sent).unwrap_or_default().lines().map(str::to_owned).collect();
        for notes in notes_pending(&self.voice.join("complaints"), &feedback, &done, &today, scope) {
            if now() != Some(Share::Text) {
                break;
            }
            let result = notes.text().and_then(|text| send(&self.url, &self.invite, &self.who, &notes.name, &text)).and_then(|_| {
                use std::io::Write;
                let mut saved = std::fs::OpenOptions::new().create(true).append(true).open(&sent).map_err(|e| e.to_string())?;
                notes.sources.iter().try_for_each(|(name, _)| writeln!(saved, "{name}")).map_err(|e| e.to_string())
            });
            if let Err(error) = result {
                say_log("logs", &format!("{error}; will retry"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_journal_is_sent_only_after_the_decision_and_the_receiver_acknowledges_it() {
        use crate::journal::Share;
        use std::io::{BufRead, BufReader, Read, Write};
        use std::net::TcpListener;

        let dir = tempfile::tempdir().unwrap();
        let day = dir.path().join("2026-11-27.jsonl");
        let consent = dir.path().join("upload-share.txt");
        let welcome = dir.path().to_path_buf();
        let now = move || super::consent(&welcome, Share::Numbers);
        let journal = "{\"kind\":\"heard\",\"text\":\"synthetic phrase\",\"latency\":42}\n";
        std::fs::write(&day, journal).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        assert_eq!(send_journal(&day, Share::Text, &now, &url, "test", "t-aabb0011"), Err("upload consent changed".into()), "text waits for «Всё с текстом»");
        crate::welcome::save(&consent, b"text").unwrap();

        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
            let mut reader = BufReader::new(&mut stream);
            let mut length = None;
            loop {
                let mut line = String::new();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" { break; }
                if let Some(header) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = Some(header.trim().parse::<usize>().unwrap());
                }
            }
            let mut body = vec![0; length.unwrap()];
            reader.read_exact(&mut body).unwrap();
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 12\r\nConnection: close\r\n\r\n{\"ok\": true}").unwrap();
            serde_json::from_slice::<serde_json::Value>(&body).unwrap()
        });
        send_journal(&day, Share::Text, &now, &url, "test", "t-aabb0011").unwrap();
        let received = server.join().unwrap();
        assert_eq!(received, super::payload("test", "t-aabb0011", "2026-11-27.jsonl", journal));
    }

    #[test]
    fn a_metrics_upload_removes_text_left_in_an_older_journal() {
        let input = r#"{"kind":"heard","t":1,"time":"19:35:16","text":"private","nested":{"name":"private","latency":35}}"#;
        let result = super::journal_payload(input, crate::journal::Share::Numbers).unwrap();
        let event: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(event, serde_json::json!({
            "kind":"heard", "t":1, "time":"19:35:16", "nested":{"latency":35}
        }));
        assert_eq!(super::journal_payload(input, crate::journal::Share::Text).unwrap(), input);
    }

    /// Every build carries the receiver and its one code: no invitation of a tester is needed (author, 2026-11-28).
    #[test]
    fn the_receiver_and_its_code_come_from_the_standard_config_only() {
        let shipped = serde_json::json!({"logs_url": "https://example.org/receiver", "invite": "release-code"});
        let (url, code) = super::route(&shipped).unwrap();
        assert_eq!((url.as_str(), code.as_str()), ("https://example.org/receiver", "release-code"));
        assert!(super::route(&serde_json::json!({"logs_url": "", "invite": "release-code"})).is_none(), "an empty value is not set");
        assert!(super::route(&serde_json::json!({"logs_url": "http://example.org", "invite": "x"})).is_none(), "only https");
    }

    /// Numbers until the person answers, text only after «Всё с текстом», nothing after «Ничего».
    #[test]
    fn what_goes_follows_the_answer_and_is_numbers_before_it() {
        use crate::journal::Share;
        let d = tempfile::tempdir().unwrap();
        assert_eq!(super::consent(d.path(), Share::Numbers), Some(Share::Numbers), "not asked yet: numbers only");
        std::fs::write(d.path().join("share.txt"), "off").unwrap();
        assert_eq!(super::consent(d.path(), Share::Numbers), None, "«Ничего» of an older version holds");
        std::fs::write(d.path().join("upload-share.txt"), "text\n").unwrap();
        assert_eq!(super::consent(d.path(), Share::Numbers), Some(Share::Text), "the newest answer wins");
        std::fs::write(d.path().join("upload-share.txt"), "off").unwrap();
        assert_eq!(super::consent(d.path(), Share::Numbers), None);
        assert_eq!(super::scope(d.path(), Share::Numbers), Share::Off, "the journal keeps nothing either");
    }

    /// A worker with a fake receiver: at the first round, before any answer, today's journal goes as numbers.
    #[test]
    fn before_any_answer_the_journal_goes_as_numbers_to_the_receiver() {
        use std::io::{BufRead, BufReader, Read, Write};
        let d = tempfile::tempdir().unwrap();
        let (state, sessions, welcome) = (d.path().join("state"), d.path().join("sessions"), d.path().join("memory/welcome"));
        std::fs::create_dir_all(&sessions).unwrap();
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        std::fs::write(sessions.join(format!("{today}.jsonl")), "{\"kind\":\"heard\",\"text\":\"synthetic words\",\"latency\":7}\n").unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let url = format!("http://{address}");
        // the fake receiver answers every post, and an empty connection ends it
        let server = std::thread::spawn(move || {
            let mut got = Vec::new();
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(&mut stream);
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" { break; }
                    if let Some(h) = line.to_ascii_lowercase().strip_prefix("content-length:") { length = h.trim().parse().unwrap(); }
                }
                if length == 0 { break; }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 12\r\nConnection: close\r\n\r\n{\"ok\": true}").unwrap();
                got.push(serde_json::from_slice::<serde_json::Value>(&body).unwrap());
            }
            got
        });
        let mut worker = super::Worker::new(state, d.path().to_path_buf(), sessions, welcome, url, "release-code".into(), crate::journal::Share::Numbers);
        worker.run(|| serde_json::json!({"report": "synthetic"}));
        drop(std::net::TcpStream::connect(address).unwrap());
        let got = server.join().unwrap();
        let journal = got.iter().find(|b| b["name"].as_str().is_some_and(|n| n.ends_with(".jsonl"))).expect("the journal went");
        assert_eq!(journal["code"], "release-code");
        assert!(!journal["text"].as_str().unwrap().contains("synthetic words"), "no text before «Всё с текстом»");
        assert!(journal["text"].as_str().unwrap().contains("latency"), "the numbers go");
    }

    use super::*;

    /// The complaint book of a finished day goes to the author with the feedback of that day under the one name of
    /// notes the receiver takes, only when the tester shares text, and each file once.
    #[test]
    fn the_notes_of_a_day_go_under_a_name_the_receiver_takes() {
        let d = tempfile::tempdir().unwrap();
        let (book, said) = (d.path().join("complaints"), d.path().join("feedback"));
        std::fs::create_dir_all(&book).unwrap();
        std::fs::create_dir_all(&said).unwrap();
        for f in ["2026-11-23.md", "2026-11-24.md", "2026-11-25.md", "notes.md"] {
            std::fs::write(book.join(f), format!("complaints {f}\n")).unwrap();
        }
        for f in ["feedback-2026-11-24.md", "feedback-2026-11-25.md"] {
            std::fs::write(said.join(f), "q\na\n").unwrap();
        }
        let text = crate::journal::Share::Text;
        assert!(notes_pending(&book, &said, &[], "2026-11-25", crate::journal::Share::Numbers).is_empty(), "numbers only: no notes");
        let notes = notes_pending(&book, &said, &[], "2026-11-25", text);
        let names: Vec<&str> = notes.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, ["feedback-2026-11-23.md", "feedback-2026-11-24.md", "feedback-2026-11-25.md"]);
        assert!(notes.iter().all(|n| receivable(&n.name)), "the receiver takes every name sent");
        assert_eq!(notes[0].text().unwrap(), "complaints 2026-11-23.md\n", "one file goes as it is");
        assert_eq!(notes[1].text().unwrap(), "# feedback-2026-11-24.md\n\nq\na\n\n# 2026-11-24.md\n\ncomplaints 2026-11-24.md\n\n", "both under their names");
        assert_eq!(notes[2].sources.len(), 1, "today's complaint book waits for tomorrow, its feedback goes now");
        let sent: Vec<String> = ["2026-11-23.md", "feedback-2026-11-24.md", "2026-11-24.md", "feedback-2026-11-25.md"].map(String::from).to_vec();
        assert!(notes_pending(&book, &said, &sent, "2026-11-25", text).is_empty(), "each file once");
        let tomorrow = notes_pending(&book, &said, &sent, "2026-11-26", text);
        assert_eq!(tomorrow.len(), 1, "the day over: its complaint book goes with its feedback, sent again whole");
        assert_eq!((tomorrow[0].name.as_str(), tomorrow[0].sources.len()), ("feedback-2026-11-25.md", 2));
    }

    /// The names of docs/log-receiver.gs, which is not changed from here: the complaint book's own name is not one.
    #[test]
    fn only_the_names_of_the_receiver_are_receivable() {
        for name in ["2026-11-23.jsonl", "machine-2026-11-23.json", "feedback-2026-11-23.md"] {
            assert!(receivable(name), "{name}");
        }
        for name in ["2026-10-08.md", "2026-11-23.messages.md", "notes.md", "feedback-x.md", "machine-.json"] {
            assert!(!receivable(name), "{name}");
        }
        let gs = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../docs/log-receiver.gs")).unwrap();
        assert!(gs.contains(r"var NAME = /^(\d{4}-\d{2}-\d{2}\.jsonl|machine-\d{4}-\d{2}-\d{2}\.json|feedback-\d{4}-\d{2}-\d{2}\.md)$/;"), "the receiver still takes these three");
    }

    #[test]
    fn today_is_sent_again_only_when_it_grew() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(grown(d.path(), "2026-11-24", 0), None, "no journal yet");
        std::fs::write(d.path().join("2026-11-24.jsonl"), "{}\n").unwrap();
        assert_eq!(grown(d.path(), "2026-11-24", 0), Some(3));
        assert_eq!(grown(d.path(), "2026-11-24", 3), None, "nothing new since the last send");
    }

    #[test]
    fn only_finished_days_not_sent_yet_are_pending_oldest_first() {
        let d = tempfile::tempdir().unwrap();
        for f in ["2026-11-22.jsonl", "2026-11-23.jsonl", "2026-11-24.jsonl", "2026-11-23.messages.md", "notes.jsonl"] {
            std::fs::write(d.path().join(f), "{}\n").unwrap();
        }
        let names = |v: Vec<PathBuf>| v.iter().map(|p| p.file_name().unwrap().to_string_lossy().to_string()).collect::<Vec<_>>();
        assert_eq!(names(pending(d.path(), &[], "2026-11-24")), ["2026-11-22.jsonl", "2026-11-23.jsonl"], "today waits, other files are not journals");
        assert_eq!(names(pending(d.path(), &["2026-11-22.jsonl".into()], "2026-11-24")), ["2026-11-23.jsonl"], "a sent day is not sent again");
    }

    #[test]
    fn the_receiver_gets_the_code_the_tester_the_name_and_the_text() {
        assert_eq!(
            payload("ab12", "t-3f9a1c2b", "2026-11-23.jsonl", "{}\n"),
            serde_json::json!({"code": "ab12", "who": "t-3f9a1c2b", "name": "2026-11-23.jsonl", "text": "{}\n"})
        );
    }

    #[test]
    fn a_tester_is_named_once_by_a_random_id_kept_on_the_computer() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("tester-id.txt");
        let first = tester_id(&f);
        assert!(first.starts_with("t-") && first.len() == 10, "{first}");
        assert_eq!(tester_id(&f), first, "the same tester stays the same folder");
    }
}
