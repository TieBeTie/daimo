use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static BROWSER_WEB: Mutex<()> = Mutex::new(());

use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Limits {
    timeout_s: u64,
    results: usize,
    snippet_chars: usize,
    page_chars: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self { timeout_s: 15, results: 5, snippet_chars: 750, page_chars: 6000 }
    }
}

#[derive(Clone, Copy)]
pub enum Request<'a> {
    Search(&'a str),
    Fetch(&'a str, Option<&'a str>),
}

fn public_url(value: &str) -> bool {
    if value.len() > 2048 {
        return false;
    }
    let Ok(uri) = value.parse::<ureq::http::Uri>() else { return false };
    let Some(authority) = uri.authority() else { return false };
    if !matches!(uri.scheme_str(), Some("http" | "https")) || authority.as_str().contains('@') {
        return false;
    }
    let host = authority.host().trim_end_matches('.');
    // Limit this tool to public domain names.
    host.contains('.') && host.bytes().any(|c| c.is_ascii_alphabetic())
        && !host.contains(':') && !host.to_ascii_lowercase().ends_with(".localhost")
        && !host.to_ascii_lowercase().ends_with(".local")
}

impl Request<'_> {
    fn payload(self, limits: &Limits) -> Result<(&'static str, Value), &'static str> {
        match self {
            Self::Search(query) if query.trim().is_empty() || query.chars().count() > 400 => Err("Use a search query of 1 to 400 characters."),
            Self::Search(query) => Ok(("web_search", json!({
                "query": query.trim(),
                "target": format!("https://www.google.com/search?q={}", urlencoding::encode(query.trim())),
                "results": limits.results.clamp(1, 10),
                "snippetChars": limits.snippet_chars.clamp(1, 2500)
            }))),
            Self::Fetch(url, query) if public_url(url) && query.is_none_or(|query| query.chars().count() <= 400) => Ok(("web_fetch", json!({
                "target": url, "pageChars": if query.is_some_and(|q| !q.trim().is_empty()) { 24000 } else { limits.page_chars.clamp(1, 24000) }
            }))),
            Self::Fetch(..) => Err("Use a public HTTP or HTTPS URL without credentials and a query of at most 400 characters."),
        }
    }

    fn output(self, data: Value, limits: &Limits) -> Result<Value, String> {
        let shorten = |value: &Value, count| value.as_str().unwrap_or_default().chars().take(count).collect::<String>();
        match self {
            Self::Search(_) => {
                let items = data["results"].as_array().ok_or("Invalid browser search response.")?;
                let results: Vec<_> = items.iter().filter(|item| item["url"].as_str().is_some_and(public_url))
                    .take(limits.results.clamp(1, 10))
                    .map(|item| json!({
                        "url": item["url"], "title": shorten(&item["title"], 300),
                        "snippet": shorten(&item["snippet"], limits.snippet_chars.clamp(1, 2500))
                    })).collect();
                Ok(json!({"ok": true, "results": results}))
            }
            Self::Fetch(_, query) => {
                let url = data["url"].as_str().filter(|url| public_url(url)).ok_or("The loaded page URL is invalid.")?;
                let text = data["content"].as_str().ok_or("Invalid browser page response.")?;
                if text.trim().is_empty() {
                    return Ok(json!({"ok":false,"url":url,"method":"browser_text","reason":"unreadable",
                        "next":"Rendered page text is empty. Use another source or state that this page could not be read."}));
                }
                let cap = limits.page_chars.clamp(1, 24000);
                let scanned_part = data["truncated"] == true;
                let query = query.map(str::trim).filter(|query| !query.is_empty());
                let passage = query.and_then(|query| find_passage(text, query, cap.min(1600)));
                if query.is_some() && passage.is_none() {
                    return Ok(json!({"ok":false,"url":url,"method":"browser_text","reason":"no_match",
                        "truncated":scanned_part,"next":"Try a synonym or another source. This only checks rendered text."}));
                }
                let content = passage.unwrap_or_else(|| text.chars().take(cap).collect());
                Ok(json!({"ok": true, "url": url, "title": shorten(&data["title"], 300), "content": content,
                    "method": "browser_text", "truncated": scanned_part || content.len() < text.len()}))
            }
        }
    }
}

/// Find text locally and include the adjacent lines for evidence such as dates, units, or caveats.
fn find_passage(text: &str, query: &str, cap: usize) -> Option<String> {
    let query = query.to_lowercase();
    let words: Vec<_> = query.split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.chars().count() >= 3 || word.chars().all(|c| c.is_ascii_digit()))
        .filter(|word| !word.is_empty()).collect();
    let lines: Vec<_> = text.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    let (at, _, offset) = lines.iter().enumerate().filter_map(|(i, line)| {
        let lower = line.to_lowercase();
        let exact = lower.find(query.as_str());
        let matching = words.iter().filter(|word| lower.contains(**word)).count();
        let score = matching + if exact.is_some() { words.len() + 1 } else { 0 };
        let offset = exact.or_else(|| words.iter().filter_map(|word| lower.find(*word)).min()).unwrap_or(0);
        (score > 0).then_some((i, score, lower[..offset].chars().count()))
    }).max_by_key(|&(i, score, _)| (score, std::cmp::Reverse(i)))?;

    let line = lines[at];
    if line.chars().count() > cap {
        return Some(line.chars().skip(offset.saturating_sub(cap / 3)).take(cap).collect());
    }
    let mut passage = line.to_string();
    if let Some(before) = at.checked_sub(1).map(|i| lines[i]).filter(|line| line.chars().count() + passage.chars().count() < cap) {
        passage = format!("{before}\n{passage}");
    }
    if let Some(after) = lines.get(at + 1) {
        let remaining = cap.saturating_sub(passage.chars().count() + 1);
        if remaining > 0 {
            passage.push('\n');
            passage.extend(after.chars().take(remaining));
        }
    }
    Some(passage)
}

pub fn run(request: Request<'_>, limits: &Limits, stop: &AtomicBool) -> Result<Value, String> {
    let (kind, mut payload) = request.payload(limits)?;
    let cancelled = || stop.load(Ordering::SeqCst);
    if cancelled() {
        return Err("cancelled".into());
    }
    // the same browser goto opens (browser::current): the person's, the one in use, or the default of Windows
    let config = crate::config::voice_dir().unwrap_or_default().join("config.json");
    let browser = crate::extension::browser(&config).ok_or("The browser in use does not support the Daimo extension: it works in the browsers on Chromium: Chrome, Brave, Edge, Vivaldi, Opera, Yandex Browser.")?;
    let _one = BROWSER_WEB.try_lock().map_err(|_| "A browser web operation is already running.")?;
    let state = crate::config::state_dir();
    let request_file = crate::readiness::Request::new(&state, "browser");
    let timeout = Duration::from_secs(limits.timeout_s.clamp(1, 45));
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let running = crate::windows::snapshot().contains(crate::browser::title_mark(browser));
    payload["kind"] = kind.into();
    payload["requestId"] = request_file.id.clone().into();
    payload["deadline"] = ((now + timeout).as_millis() as u64).into();
    payload["observe"] = (!running).into();
    let target = payload["target"].as_str().unwrap_or_default().to_string();
    std::fs::create_dir_all(&state).map_err(|_| "Could not open the local browser bridge.")?;
    request_file.write(&state.join(format!("browser-web-live-{}.json", request_file.id)), json!({"requestId":request_file.id}))
        .map_err(|_| "Could not start the local browser request.")?;
    request_file.write(&state.join(format!("browser-web-{browser}.json")), payload)
        .map_err(|_| "Could not send the request to the browser extension.")?;
    if !running && !crate::browser::launch_in(browser, crate::browser::profile(&config).as_deref(), &target) {
        return Err(format!("Could not open {}.", crate::browser::label(browser)));
    }
    let event = request_file.wait_event(timeout, &cancelled).map_err(|error| {
        if cancelled() { "cancelled".into() }
        else if error.starts_with("browser readiness timeout:") {
            "The browser did not return the page. Check the Daimo extension in Settings → Interface. Reload it if it was already installed.".into()
        } else { error }
    })?;
    if event["kind"] != kind {
        return Err("The extension did not return web data. Reload the extension and try again.".into());
    }
    request.output(event["data"].clone(), limits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reading_for_a_fact_returns_the_matching_section_with_its_source() {
        let page = json!({
            "url": "https://example.org/docs",
            "content": "Introduction\n\nWindows support starts in version 2.4.\n\nMore details"
        });
        let result = Request::Fetch("https://example.org/docs", Some("Windows support")).output(page, &Limits::default()).unwrap();
        assert_eq!(result["method"], "browser_text");
        assert!(result["content"].as_str().unwrap().contains("version 2.4"));
        let missing = Request::Fetch("https://example.org/docs", Some("license"))
            .output(json!({"url":"https://example.org/docs","content":"Introduction"}), &Limits::default()).unwrap();
        assert_eq!(missing["reason"], "no_match");
        let unreadable = Request::Fetch("https://example.org/docs", None)
            .output(json!({"url":"https://example.org/docs","content":""}), &Limits::default()).unwrap();
        assert_eq!(unreadable["reason"], "unreadable");
    }

    #[test]
    fn requests_validate_input_and_keep_web_sources_bounded() {
        let limits = Limits { results: 1, snippet_chars: 4, page_chars: 3, ..Limits::default() };
        assert!(Request::Search(" ").payload(&limits).is_err());
        assert!(Request::Fetch("file:///private", None).payload(&limits).is_err());
        assert!(Request::Fetch("http://127.0.0.1", None).payload(&limits).is_err());
        assert!(Request::Fetch("https://user:password@example.org", None).payload(&limits).is_err());
        let req = Request::Search("rust");
        assert_eq!(req.payload(&limits).unwrap().1["results"], 1);
        assert_eq!(req.payload(&limits).unwrap().0, "web_search");
        assert_eq!(Request::Fetch("https://example.org", None).payload(&limits).unwrap().0, "web_fetch");
        let output = req.output(json!({"results":[
            {"url":"https://example.org","title":"Source","snippet":"кириллица"},
            {"url":"https://example.com","title":"Other"}
        ]}), &limits).unwrap();
        assert_eq!(output["results"].as_array().unwrap().len(), 1);
        assert_eq!(output["results"][0]["snippet"], "кири");
        let output = Request::Fetch("https://example.org", None).output(json!({"url":"https://example.org","content":"abcdef"}), &limits).unwrap();
        assert_eq!(output["content"], "abc");
        assert_eq!(output["truncated"], true);
        assert_eq!(run(req, &limits, &AtomicBool::new(true)).unwrap_err(), "cancelled");
    }
}
