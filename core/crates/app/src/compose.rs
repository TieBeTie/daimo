//! What goes in front of my phrase, as in voice_loop.compose: now and then a reminder of the rules so that the model
//! does not drift, where I cut in, that the recognition ran on the processor, and what the editor shows.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::extract;
use voice::speaker::Interrupt;

/// What the editor shows, from the file the Cursor extension and the Obsidian plugin keep current
/// (~/.tutor-mcp/active.json). One line in front of the phrase instead of a tool call of about 2 s.
pub struct Screen {
    pub active: PathBuf,
    pub roots: Vec<PathBuf>,
    pub blocked: Vec<String>,
    /// the language whose words tell that a phrase speaks of the screen (config.json locale, commands::hear)
    pub locale: String,
    last: Option<(String, String)>,
    seen_lassos: std::collections::HashSet<String>,
    formulas: Option<Formulas>,
    /// the LaTeX of the crops already recognized, by crop path
    recognized: Recognized,
    extract_match: extract::Match,
}

/// Turns a lasso's crop (a PNG path) into LaTeX, or nothing when the recognizer is off or still loading.
pub type Formulas = Arc<dyn Fn(&Path) -> Option<String> + Send + Sync>;

type Recognized = Arc<Mutex<HashMap<String, String>>>;

/// The LaTeX of a crop: from what is recognized already, else recognized now (and kept).
fn recognize(formulas: &Formulas, recognized: &Recognized, image: &str) -> Option<String> {
    if let Some(done) = recognized.lock().ok()?.get(image) {
        return Some(done.clone());
    }
    let latex = formulas(Path::new(image)).filter(|l| !l.trim().is_empty())?;
    recognized.lock().ok()?.insert(image.to_string(), latex.clone());
    Some(latex)
}

impl Screen {
    pub fn with_formulas(mut self, formulas: Formulas) -> Self {
        self.formulas = Some(formulas);
        self
    }

    /// Every `every` looks at the lassos in the queue and recognizes the new crops at once, in the background, so that
    /// the formula is ready by the time a message is written. Needs `with_formulas` first.
    pub fn with_prefetch(self, every: Duration) -> Self {
        let Some(formulas) = self.formulas.clone() else { return self };
        let (active, recognized) = (self.active.clone(), self.recognized.clone());
        std::thread::spawn(move || loop {
            std::thread::sleep(every);
            let Ok(raw) = std::fs::read_to_string(&active) else { continue };
            let Ok(state) = serde_json::from_str::<serde_json::Value>(&raw) else { continue };
            for item in state["lasso_queue"].as_array().into_iter().flatten() {
                if let Some(image) = item["image"].as_str().filter(|i| !i.is_empty()) {
                    recognize(&formulas, &recognized, image);
                }
            }
        });
        self
    }

    pub fn new(active: PathBuf, roots: Vec<PathBuf>, blocked: Vec<String>) -> Self {
        Self { active, roots, blocked, locale: String::new(), last: None, seen_lassos: std::collections::HashSet::new(), formulas: None, recognized: Default::default(), extract_match: extract::Match::default() }
    }

    pub fn with_extract_match(mut self, m: extract::Match) -> Self {
        self.extract_match = m;
        self
    }

    /// The line, when what is shown has changed or the phrase speaks of it ("здесь", "этот файл").
    pub fn header(&mut self, text: &str) -> String {
        let Ok(raw) = std::fs::read_to_string(&self.active) else { return String::new() };
        let Ok(state) = serde_json::from_str::<serde_json::Value>(&raw) else { return String::new() };
        let Some(path) = state["path"].as_str() else { return String::new() };
        let p = Path::new(path);
        let low = |p: &Path| p.to_string_lossy().to_lowercase().replace('/', "\\");
        let inside = self.roots.iter().any(|r| low(p).starts_with(&low(r)));
        let blocked = p.components().any(|c| self.blocked.iter().any(|b| c.as_os_str() == b.as_str()));
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let hidden = !inside || blocked || name.starts_with(".env");
        // what is under the pointer, selected or lassoed goes along only when the phrase speaks of the screen;
        // the open file and the line are named whenever they change
        let asked = crate::commands::hear(&self.locale).of_screen(text);
        let mut lassos = Vec::new();
        if let Some(queue) = state["lasso_queue"].as_array() {
            self.seen_lassos.retain(|id| queue.iter().any(|item| item["id"].as_str() == Some(id.as_str())));
            for item in queue.iter().take(10) {
                let (Some(id), Some(event_path), Some(event_text)) = (item["id"].as_str(), item["path"].as_str(), item["text"].as_str()) else { continue };
                if self.seen_lassos.contains(id) { continue; }
                let ep = Path::new(event_path);
                let permitted = self.roots.iter().any(|r| low(ep).starts_with(&low(r)))
                    && !ep.components().any(|c| self.blocked.iter().any(|b| c.as_os_str() == b.as_str()))
                    && !ep.file_name().and_then(|n| n.to_str()).unwrap_or_default().starts_with(".env");
                if permitted {
                    // a circled thing is an act of mine: it goes with my next message, once, whatever that says
                    self.seen_lassos.insert(id.to_string());
                    // the file is named once: a lasso on the open file does not repeat its path
                    let whose = if event_path == path { String::new() } else { format!("{event_path}: ") };
                    let mut line = format!("{whose}«{}»", event_text.chars().take(300).collect::<String>());
                    let latex = item["image"].as_str().zip(self.formulas.as_ref()).and_then(|(img, f)| recognize(f, &self.recognized, img));
                    if let Some(latex) = latex {
                        line.push_str(&format!(" formula «{}»", latex.chars().take(400).collect::<String>()));
                        let exact = item["page"].as_u64().and_then(|page| {
                            let text = std::fs::read_to_string(extract::extract_of(ep)?).ok()?;
                            let formulas = extract::page_formulas(&text, page as u32);
                            extract::closest(&latex, &formulas, item["at"].as_f64(), &self.extract_match).map(str::to_string)
                        });
                        if let Some(exact) = exact {
                            line.push_str(&format!(" in the lecture text «{}»", exact.chars().take(400).collect::<String>()));
                        }
                    }
                    if let Some(image) = item["image"].as_str().filter(|i| !i.is_empty()) {
                        let page = item["page"].as_u64().map(|n| format!(" page {n},")).unwrap_or_default();
                        line.push_str(&format!(" PDF{page} image: {image}"));
                    }
                    lassos.push(line);
                }
            }
        }
        let share = !hidden && asked;
        let selected = if share { state["selected"].as_str().unwrap_or_default() } else { "" };
        let pointing = if share { state["pointer"]["text"].as_str().unwrap_or_default() } else { "" };
        let has_selection = share && (state["selection"].as_array().is_some_and(|s| s.len() == 2) || !selected.is_empty() || state["pdf"]["text"].as_str().is_some_and(|t| !t.is_empty()));
        let key = (path.to_string(), format!("{selected}\n{pointing}\n{}\n{}\n{}", state["line"], state["selection"], state["pdf"]));
        if self.last.as_ref() == Some(&key) && !crate::commands::hear(&self.locale).of_screen(text) && !has_selection && pointing.is_empty() && lassos.is_empty() {
            return String::new();
        }
        self.last = Some(key);
        if hidden {
            return if lassos.is_empty() { format!("{SCREEN} a file outside the folders you may read]\n") }
                else { format!("{SCREEN} a file outside the folders you may read; lassos in order {}]\n", lassos.join("; ")) };
        }
        let mut parts = vec![format!("file {path}"), format!("cursor line {}", state["line"])];
        if let Some(sel) = state["selection"].as_array().filter(|s| s.len() == 2).filter(|_| asked) {
            parts.push(format!("selected lines {}-{}", sel[0], sel[1]));
        }
        if !selected.is_empty() {
            parts.push(format!("selected text «{}»", selected.chars().take(600).collect::<String>()));
        }
        if let (true, Some(text)) = (share, state["pdf"]["text"].as_str().filter(|t| !t.is_empty())) {
            let page = state["pdf"]["page"].as_u64().map(|n| format!(", page {n}")).unwrap_or_default();
            parts.push(format!("selection in PDF{page}: «{}»", text.chars().take(600).collect::<String>()));
        }
        if !pointing.is_empty() {
            parts.push(format!("mouse pointing at «{}»", pointing.chars().take(300).collect::<String>()));
        }
        if !lassos.is_empty() { parts.push(format!("lassos in order {}", lassos.join("; "))); }
        format!("{SCREEN} {}]\n", parts.join(", "))
    }
}

/// The tags the parts Daimo puts before the person's words open with: one list for writing them ([`Composer::compose`],
/// the screen line, actions.rs for a command error) and for splitting a message again ([`parts`]).
pub const REMINDER: &str = "[Reminder, not from the user:";
pub const RECOGNISED: &str = "[Recognised on the processor:";
pub const SCREEN: &str = "[screen:";
pub const BROWSER: &str = "[browser selection:";
pub const WINDOWS: &str = "[windows:";
pub const COMMAND_ERROR: &str = "[Command error";
pub const INTERRUPTED: &str = "[Interrupted:";

/// The reminder of a mode as a person reads it: its rules sentence by sentence without square brackets, and the
/// markers it shows, read by the parser of the replies (speech::MarkerFilter). A sentence that shows markers is said
/// by the cards of their commands, so it is not among the rules.
pub fn reminder_parts(text: &str) -> (Vec<String>, Vec<speech::Marker>) {
    let body = text.trim();
    let body = body.strip_prefix(REMINDER).unwrap_or(body);
    let body = body.strip_suffix(']').unwrap_or(body);
    let mut filter = speech::MarkerFilter::new();
    let mut pieces = filter.feed(body);
    pieces.extend(filter.flush());
    let markers = pieces.into_iter().filter_map(|p| match p { speech::Piece::Marker(m) => Some(m), _ => None }).collect();
    let mut rules = Vec::new();
    let (mut depth, mut start) = (0i32, 0usize);
    let chars: Vec<(usize, char)> = body.char_indices().collect();
    for (n, &(i, ch)) in chars.iter().enumerate() {
        match ch {
            '[' => depth += 1,
            ']' => depth -= 1,
            '.' | '!' | '?' if depth <= 0 && chars.get(n + 1).is_none_or(|(_, next)| next.is_whitespace()) => {
                rules.push(body[start..i + ch.len_utf8()].to_string());
                start = i + ch.len_utf8();
            }
            _ => {}
        }
    }
    rules.push(body[start..].to_string());
    let rules = rules.into_iter()
        .filter(|r| !r.contains("[["))
        .map(|r| r.replace(['[', ']'], "").split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|r| !r.is_empty())
        .collect();
    (rules, markers)
}

/// A part of a message that is not the person's words, by what it is for a person: the context of an earlier
/// conversation, the reminder of the mode, Daimo's other rules (a cut-in, a demo step), the note of the processor, the
/// screen, the windows, an error of a command. Each is a chip of its own in the main window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Earlier,
    Reminder,
    Rules,
    Recognition,
    Screen,
    Windows,
    CommandError,
}

impl Part {
    /// The locale key of its chip.
    pub fn key(self) -> &'static str {
        match self {
            Part::Earlier => "part.earlier",
            Part::Reminder => "part.reminder",
            Part::Rules => "part.rules",
            Part::Recognition => "part.recognition",
            Part::Screen => "part.screen",
            Part::Windows => "part.windows",
            Part::CommandError => "part.command_error",
        }
    }
}

const TAGS: [(&str, Part); 7] = [
    (REMINDER, Part::Reminder),
    (RECOGNISED, Part::Recognition),
    (SCREEN, Part::Screen),
    (BROWSER, Part::Screen),
    (WINDOWS, Part::Windows),
    (COMMAND_ERROR, Part::CommandError),
    (crate::handoff::EARLIER, Part::Earlier),
];

/// The kind of a part by the tag it opens with; a bracketed part of no known tag is one of Daimo's rules.
pub fn part_of(text: &str) -> Part {
    TAGS.iter().find(|(tag, _)| text.trim_start().starts_with(tag)).map_or(Part::Rules, |(_, part)| *part)
}

/// Where the bracket that opens `text` closes, the brackets inside it counted (a reminder names `[screen]`).
fn closing(text: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (i, c) in text.char_indices() {
        match c {
            '[' => depth += 1,
            ']' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// The parts of a message the model received, the way [`Composer::compose`] puts them together: each bracketed part
/// before the words by its [`Part`] (the screen line with the selection of the browser and the windows line apart),
/// and the person's words. A message that is a marker's result sent back by Daimo (`[run: cargo test]` and its JSON)
/// is that result. One reading for the chat of the main window and the first words of a chat (chats::own_words).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Parts {
    pub notes: Vec<(Part, String)>,
    pub screen: Option<String>,
    pub windows: Option<String>,
    pub words: String,
    pub result: Option<Returned>,
}

/// The result of a marker of Daimo's tools as Daimo sends it to the model: the tool, its argument and its JSON.
#[derive(Debug, Clone, PartialEq)]
pub struct Returned {
    pub name: String,
    pub arg: String,
    pub json: serde_json::Value,
}

impl From<&str> for Parts {
    fn from(words: &str) -> Self {
        Parts { words: words.to_string(), ..Parts::default() }
    }
}

/// Where the part `rest` begins with ends: its closing bracket; the list of windows is one line, whatever brackets the
/// titles hold.
fn part_end(rest: &str) -> Option<usize> {
    if rest.starts_with("[windows:") {
        let line = rest.split('\n').next()?.trim_end();
        return line.ends_with(']').then(|| line.len() - 1);
    }
    closing(rest)
}

/// A message split into its [`Parts`]. Each part in square brackets before the words, over one line or several and
/// with brackets inside, is a part of its kind; the first text outside them starts the words.
pub fn parts(message: &str) -> Parts {
    let mut p = Parts::default();
    let rest = match message.rsplit_once(crate::handoff::CURRENT) {
        Some((earlier, rest)) => {
            p.notes.push((Part::Earlier, earlier.trim().to_string()));
            rest
        }
        None => message,
    };
    let rest = rest.trim_start_matches(['\r', '\n']);
    // a result of a marker: `[NAME: ARG]` of a tool of the list, then its JSON
    if let Some((head, json)) = rest.split_once('\n') {
        let head = head.trim();
        let tool = head.strip_prefix('[').and_then(|h| h.strip_suffix(']')).and_then(|h| h.split_once(':'));
        if let Some((name, arg)) = tool.filter(|(name, _)| crate::api_tools::definitions().iter().any(|d| d["function"]["name"] == name.trim())) {
            if let Ok(json) = serde_json::from_str::<serde_json::Value>(json.trim()) {
                p.result = Some(Returned { name: name.trim().into(), arg: arg.trim().into(), json });
                return p;
            }
        }
    }
    let mut rest = rest.trim_start();
    while let Some(end) = rest.starts_with('[').then(|| part_end(rest)).flatten() {
        let t = rest[..=end].trim().to_string();
        rest = rest[end + 1..].trim_start();
        match part_of(&t) {
            Part::Screen => p.screen = Some(match p.screen.take() { Some(s) => format!("{s}\n{t}"), None => t }),
            Part::Windows => p.windows = Some(t),
            part => p.notes.push((part, t)),
        }
    }
    p.words = rest.trim().to_string();
    p
}

/// The file the screen line names, by its name, and its line: `[screen: file C:/v/note.md, cursor line 12, …]`.
pub fn screen_place(screen: &str) -> Option<(String, Option<u64>)> {
    let body = screen.lines().find(|l| l.starts_with("[screen: file "))?.strip_prefix("[screen: file ")?.trim_end_matches(']');
    let (path, rest) = body.split_once(", cursor line ").unwrap_or((body, ""));
    let name = Path::new(path.trim()).file_name()?.to_string_lossy().into_owned();
    let line = rest.split(|c: char| !c.is_ascii_digit()).next().and_then(|n| n.parse().ok());
    Some((name, line))
}

pub struct Composer {
    /// the mode now: [`Composer::set_mode`] changes it and starts the count of its blocks over
    pub mode: String,
    /// all modes, each with its blocks (modes.rs)
    pub modes: crate::modes::Modes,
    /// the tokens of the conversation at the last turn, as the platform reported them (`Ev::Usage`, talk.rs)
    pub tokens: Arc<std::sync::atomic::AtomicU64>,
    /// the tokens at which the conversation is compacted (Config::compact_tokens)
    pub compact: u64,
    pub screen: Screen,
    /// when each block of the mode went in last
    schedule: crate::modes::Schedule,
    demo_step: u8,
    last_windows: String,
    /// the folder of notes the user chose: {workspace} of the reminder (config.json workspace)
    pub workspace: String,
    /// the words of the user's language the reminder names (config prompt_words)
    pub words: Vec<(String, String)>,
}

fn clip(s: &str) -> String {
    if s.chars().count() < 160 {
        s.to_string()
    } else {
        s.chars().take(157).collect::<String>() + "..."
    }
}

impl Composer {
    pub fn new(modes: crate::modes::Modes, mode: String, compact: u64, screen: Screen) -> Self {
        Self {
            mode, modes, tokens: Default::default(), compact, screen, schedule: Default::default(), demo_step: 0,
            last_windows: String::new(), workspace: String::new(), words: Vec::new(),
        }
    }

    /// Another mode: its blocks count from the start, the first of them go in with the next phrase.
    pub fn set_mode(&mut self, mode: &str) {
        self.mode = mode.to_string();
        self.schedule = Default::default();
    }

    pub fn compose(&mut self, text: &str, cut: Option<Interrupt>, on_cpu: bool) -> String {
        self.compose_said(text, text, cut, on_cpu)
    }

    /// The message of `text` (what goes, notes of the program included), with `user` the person's own words in it: only
    /// they ask for a step of the demo.
    pub fn compose_said(&mut self, text: &str, user: &str, cut: Option<Interrupt>, on_cpu: bool) -> String {
        let mut pre = String::new();
        let mode = self.modes.get(&self.mode).cloned();
        if let Some(mode) = &mode {
            let tokens = self.tokens.load(std::sync::atomic::Ordering::SeqCst);
            for i in self.schedule.due(&mode.file.blocks, tokens, self.compact) {
                // a file it includes is read at each insertion: the script of the demo is edited while the tutor runs
                match mode.block(&mode.file.blocks[i]) {
                    Ok(text) => {
                        pre += &brain::prompt::fill(&text, &self.workspace, &self.words);
                        pre += "\n";
                    }
                    Err(e) => crate::log::say_log("mode", &format!("{}: block {}: {e}", mode.id, mode.file.blocks[i].file)),
                }
            }
        }
        if let Some(cut) = cut {
            let at = match &cut.playing {
                Some(p) => format!("while you were saying «{}»", clip(p)),
                None => "between two of your sentences".into(),
            };
            let rest = if cut.unplayed.is_empty() {
                String::new()
            } else {
                let u: Vec<String> = cut.unplayed.iter().map(|u| clip(u)).collect();
                format!(" These sentences of yours were never spoken: {}.", u.join(" / "))
            };
            pre += &format!(
                "{INTERRUPTED} I started talking {at}, so I heard your answer only up to there.{rest} Do not repeat it unless I ask.]\n"
            );
        }
        if on_cpu {
            pre += &format!("{RECOGNISED} English terms may come in Cyrillic, written by sound.]\n");
        }
        pre += &self.screen.header(text);
        // the windows in words, not in pixels: goto places them by the same words
        let mut windows = crate::windows::for_model();
        if let Some(dir) = self.screen.active.parent() {
            pre += &crate::windows::browser_selection(dir, &windows);
            let contexts = crate::windows::contexts(dir);
            if !contexts.is_empty() { windows += &format!("; editors: {contexts}"); }
        }
        if !windows.is_empty() && self.last_windows != windows {
            pre += &format!("{WINDOWS} {windows}]\n");
            self.last_windows = windows;
        }
        if let Some(mode) = mode.filter(|m| m.file.steps) {
            if let Some(step) = crate::commands::hear(&self.screen.locale).demo_step(user).filter(|_| !user.trim().is_empty()) {
                self.demo_step = step;
                pre += &format!("[Demo action {step}]\n");
                match mode.step(step) {
                    Ok(instruction) => { pre += instruction.trim();pre += "\n"; },
                    Err(_) => pre += "The current demo step instruction file is missing. Say so; do not invent or execute the step.\n",
                }
            } else {
                pre += "[Demo: act by the scenario in your demo prompt for what the user just said, the current step only. For wait/stop stay silent.]\n";
            }
        }
        pre + text
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_selection_in_a_pdf_names_its_page_and_text() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("lecture.pdf").to_string_lossy().to_string();
        let state = serde_json::json!({"path":file,"line":1,"selection":null,"pdf":{"page":7,"text":"x_t = alpha"}});
        std::fs::write(d.path().join("active.json"), state.to_string()).unwrap();
        let mut s = super::Screen::new(d.path().join("active.json"), vec![d.path().to_path_buf()], vec![]);
        let line = s.header("вот это выдели");
        assert!(line.contains("selection in PDF, page 7: «x_t = alpha»"), "{line}");
        assert!(!s.header("что-то совсем другое").contains("selection in PDF"), "named only when the phrase speaks of the screen");
    }

    #[test]
    fn lasso_queue_is_reported_once_in_order() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("note.md");
        let state = serde_json::json!({"path":file,"line":1,"lasso_queue":[{"id":"a","path":file,"text":"first"},{"id":"b","path":file,"text":"second"}]});
        std::fs::write(d.path().join("active.json"), state.to_string()).unwrap();
        let mut s = super::Screen::new(d.path().join("active.json"), vec![d.path().to_path_buf()], vec![]);
        let h = s.header("explain");
        assert!(h.contains("first") && h.contains("second") && h.find("first") < h.find("second"), "{h}");
        let state = serde_json::json!({"path":file,"line":1,"lasso_queue":[{"id":"c","path":file,"text":"third"},{"id":"d","path":file,"text":"fourth"}]});
        std::fs::write(d.path().join("active.json"), state.to_string()).unwrap();
        let h = s.header("что это");
        assert!(h.contains("third") && h.contains("fourth") && h.find("third") < h.find("fourth"), "{h}");
        assert!(!s.header("а это что").contains("third"), "once");
    }
    #[test]
    fn lasso_with_a_crop_carries_the_recognized_formula() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("book.pdf");
        let state = serde_json::json!({"path":file,"line":1,"lasso_queue":[{"id":"a","path":file,"text":"x","image":"crop.png"},{"id":"b","path":file,"text":"plain"}]});
        std::fs::write(d.path().join("active.json"), state.to_string()).unwrap();
        let mut s = super::Screen::new(d.path().join("active.json"), vec![d.path().to_path_buf()], vec![])
            .with_formulas(std::sync::Arc::new(|p| Some(format!("F({})", p.display()))));
        let h = s.header("что это");
        assert!(h.contains("«x» formula «F(crop.png)»"), "{h}");
        assert!(h.contains("«plain»") && !h.contains("«plain» formula"), "{h}");
    }
    #[test]
    fn a_recognized_formula_is_replaced_by_the_formula_of_the_page_in_the_extract() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("book.pdf");
        std::fs::write(d.path().join("book.md"), "# t\n\n## Page 3\n\n$$\nA = \\frac{1}{2} x^2\n$$\n\n$$\ny_t = f(x_t) + g\n$$\n").unwrap();
        let state = serde_json::json!({"path":file,"line":1,"lasso_queue":[{"id":"a","path":file,"text":"(an area)","page":3,"at":0.9,"image":"crop.png"}]});
        std::fs::write(d.path().join("active.json"), state.to_string()).unwrap();
        let mut s = super::Screen::new(d.path().join("active.json"), vec![d.path().to_path_buf()], vec![])
            .with_formulas(std::sync::Arc::new(|_| Some("y _ { t } = f ( x _ { t } ) +".to_string())));
        let h = s.header("что это");
        assert!(h.contains("formula «y _ { t } = f ( x _ { t } ) +»"), "{h}");
        assert!(h.contains("in the lecture text «y_t = f(x_t) + g»"), "{h}");
    }
    #[test]
    fn a_lasso_goes_with_the_next_message_whatever_it_says_and_only_once() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("book.pdf");
        let state = serde_json::json!({"path":file,"line":1,"lasso_queue":[{"id":"a","path":file,"text":"circled"}]});
        std::fs::write(d.path().join("active.json"), state.to_string()).unwrap();
        let mut s = super::Screen::new(d.path().join("active.json"), vec![d.path().to_path_buf()], vec![]);
        assert!(s.header("авиол").contains("circled"), "it goes with the very next message");
        assert!(!s.header("что я обвёл").contains("circled"), "and is not repeated");
    }
    #[test]
    fn a_circled_formula_is_recognized_at_once_in_the_background_and_only_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("book.pdf");
        let state = serde_json::json!({"path":file,"line":1,"lasso_queue":[{"id":"a","path":file,"text":"x","image":"crop.png"}]});
        std::fs::write(d.path().join("active.json"), state.to_string()).unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let mut s = super::Screen::new(d.path().join("active.json"), vec![d.path().to_path_buf()], vec![])
            .with_formulas(Arc::new(move |_| {
                counted.fetch_add(1, Ordering::SeqCst);
                Some("F".to_string())
            }))
            .with_prefetch(Duration::from_millis(10));
        let waited = Instant::now();
        while calls.load(Ordering::SeqCst) == 0 && waited.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1, "recognized before any message was written");
        std::thread::sleep(Duration::from_millis(100));
        assert!(s.header("привет").contains("formula «F»"));
        assert_eq!(calls.load(Ordering::SeqCst), 1, "the message reuses it, and the watcher does not repeat it");
    }
    #[test]
    fn lasso_over_an_area_without_text_names_the_image() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("lecture.pdf");
        let state = serde_json::json!({"path":file,"line":1,"lasso_queue":[{"id":"a","path":file,"text":"(an area without a text layer; see the image)","page":4,"image":"C:/crops/1.png"}]});
        std::fs::write(d.path().join("active.json"), state.to_string()).unwrap();
        let mut s = super::Screen::new(d.path().join("active.json"), vec![d.path().to_path_buf()], vec![]);
        let h = s.header("что это");
        assert!(h.contains("PDF page 4, image: C:/crops/1.png"), "{h}");
    }
    #[test]
    fn demo_does_not_execute_a_negated_or_rehearsal_request() {
        for text in [
            "Do not add a comment",
            "Don't add a comment",
            "Wait, can you explain it in a new note?",
            "I am rehearsing: can you add a comment?",
            "Не добавляй комментарий",
            "Это репетиция, добавь комментарий",
        ] {
            assert_eq!(crate::commands::hear("ru").demo_step(text), None, "{text}");
        }
    }
    #[test]
    fn demo_attaches_the_current_action_to_every_matching_request() {
        let d = tempfile::tempdir().unwrap();
        for step in 1..=4 {
            std::fs::write(d.path().join(format!("step-{step}.txt")), format!("INSTRUCTION-{step}")).unwrap();
        }
        let mut c = composer(d.path());
        c.modes.list.push(mode(d.path(), "demo", vec![], true));
        c.set_mode("demo");
        for (text, step) in [
            ("What does a spark do?", 1),
            ("Can you explain it in a minute?", 2),
            ("Can you explain it?", 2),
            ("Can't you explain it?", 2),
            ("Can’t you explain it?", 2),
            ("Uh can you explain it in", 2),
            ("Can you explain it in a new note?", 2),
            ("Can you explain it in a new note?", 2),
            ("Where does this happen in the code?", 3),
            ("Can you add a comment explaining why V stays unchanged?", 4),
        ] {
            let got = c.compose(text, None, false);
            assert!(got.contains(&format!("[Demo action {step}]")), "{got}");
            assert!(got.contains(&format!("INSTRUCTION-{step}")), "{got}");
            assert!(got.ends_with(text));
        }
        let got = c.compose("wait", None, false);
        assert!(!got.contains("INSTRUCTION-4"), "a pause must not repeat an edit");
        c.set_mode("tutor");
        assert!(!c.compose("What does this code do?", None, false).contains("[Demo action"), "a mode without steps");
        // the demo of 2026-12-03: a refused goto came back to the model as a note («write the application … note.md»),
        // the note was taken for «note + write», and the old RoPE explanation played in the middle of demo 3. Only
        // the person's own words ask for a step; a note of the program never does.
        c.set_mode("demo");
        let note = "[Command error: write the application, the project and the target: [[goto: obsidian | C:/full/path/of/vault | relative/note.md:LINE]]]";
        assert!(!c.compose_said(note, "", None, false).contains("[Demo action"));
        assert!(c.compose_said(&format!("{note} Can you explain it?"), "Can you explain it?", None, false).contains("[Demo action 2]"));
    }
    #[test]
    fn a_block_holds_the_file_it_includes_as_it_is_now() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("reminder.txt"), "[Demo reminder]\n{include:script.md}\n").unwrap();
        std::fs::write(d.path().join("script.md"), "STEP ONE\n").unwrap();
        let mut c = composer(d.path());
        c.modes.list.push(mode(d.path(), "demo", vec![block("reminder.txt", 0, Some(1))], false));
        c.set_mode("demo");
        assert!(c.compose("x", None, false).contains("STEP ONE"));
        std::fs::write(d.path().join("script.md"), "STEP TWO\n").unwrap();
        c.tokens.store(1, Ordering::SeqCst);
        assert!(c.compose("x", None, false).contains("STEP TWO"), "an edit of the script needs no restart");
    }
    #[test]
    fn a_mode_switched_to_gets_its_first_blocks_at_once() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("reminder.txt"), "[Demo reminder]\n").unwrap();
        let mut c = composer(d.path());
        c.modes.list.push(mode(d.path(), "demo", vec![block("reminder.txt", 0, Some(5000))], false));
        assert!(c.compose("x", None, false).starts_with("[Reminder]"));
        c.set_mode("demo");
        assert!(c.compose("x", None, false).starts_with("[Demo reminder]"), "its count starts over");
        assert!(!c.compose("x", None, false).starts_with("[Demo reminder]"));
        c.set_mode("tutor");
        assert!(c.compose("x", None, false).starts_with("[Reminder]"), "back again: its first block at once too");
    }
    #[test]
    fn the_shipped_demo_reminder_holds_the_english_attention_script() {
        let voice = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice");
        let d = tempfile::tempdir().unwrap();
        let mut c = composer(d.path());
        c.modes = crate::modes::Modes::load(&voice.join("prompts"), &[voice.join("modes")]).unwrap();
        c.set_mode("demo");
        let reminder = c.compose("x", None, false);
        assert!(reminder.contains("Why divide by this?"));
        let script = std::fs::read_to_string(voice.join("modes/demo/demo-attention.txt")).unwrap();
        assert!(reminder.contains(script.trim_end()));
        assert!(!reminder.contains("Проверь почту"));
    }
    #[test]
    fn a_selection_is_named_only_when_the_phrase_speaks_of_the_screen() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("rope.py");
        let state = serde_json::json!({"path":file,"line":22,"selection":[22,22]});
        std::fs::write(d.path().join("active.json"), state.to_string()).unwrap();
        let mut s = super::Screen::new(d.path().join("active.json"), vec![d.path().to_path_buf()], vec![]);
        assert!(!s.header("What does a spark do?").contains("selected lines"));
        assert!(s.header("What does this do?").contains("selected lines 22-22"));
        assert!(s.header("What does this do?").contains("selected lines 22-22"), "again, every time I speak of it");
    }
    #[test]
    fn pointer_text_is_sent_only_when_the_phrase_speaks_of_the_screen() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("note.md");
        let state = serde_json::json!({"path":file,"line":1,"pointer":{"text":"Q and K","line":7}});
        std::fs::write(d.path().join("active.json"), state.to_string()).unwrap();
        let mut s = super::Screen::new(d.path().join("active.json"), vec![d.path().to_path_buf()], vec![]);
        assert!(!s.header("Why is the loss flat?").contains("Q and K"));
        assert!(s.header("Where does this happen?").contains("pointing at «Q and K»"));
    }
    use super::*;
    use crate::modes::{Block, Mode, ModeFile, Modes};
    use std::sync::atomic::Ordering;

    fn block(file: &str, from: i64, every: Option<u64>) -> Block {
        Block { file: file.into(), from, every }
    }

    /// A mode `id` of the folder `dir` with these blocks.
    fn mode(dir: &Path, id: &str, blocks: Vec<Block>, steps: bool) -> Mode {
        let title = [("ru", id), ("en", id)].map(|(l, t)| (l.to_string(), t.to_string())).into();
        let file = ModeFile { title, base: None, prompt: "p.txt".into(), blocks, tools: vec![], live_window: false, gpu_busy: false, steps };
        Mode { id: id.into(), dir: dir.to_path_buf(), file }
    }

    /// The tutor with its reminder every 3000 tokens.
    fn composer(dir: &Path) -> Composer {
        std::fs::write(dir.join("tutor-reminder.txt"), "[Reminder]\n").unwrap();
        let screen = Screen::new(dir.join("active.json"), vec![dir.to_path_buf()], vec![".git".into(), "token".into()]);
        let modes = Modes { list: vec![mode(dir, "tutor", vec![block("tutor-reminder.txt", 0, Some(3000))], false)], errors: vec![], dirs: vec![] };
        Composer::new(modes, "tutor".into(), 300_000, screen)
    }

    #[test]
    fn a_block_comes_back_after_its_step_in_tokens_of_the_conversation() {
        let d = tempfile::tempdir().unwrap();
        let mut c = composer(d.path());
        let got: Vec<bool> = [0, 1000, 2999, 3000, 3500, 6000]
            .map(|t| {
                c.tokens.store(t, Ordering::SeqCst);
                c.compose("x", None, false).starts_with("[Reminder]")
            })
            .into();
        assert_eq!(got, [true, false, false, true, false, true], "phrases do not count, tokens do");
    }
    #[test]
    fn where_i_cut_in_and_what_was_never_said() {
        let d = tempfile::tempdir().unwrap();
        let mut c = composer(d.path());
        c.compose("x", None, false);
        let cut = Interrupt {
            playing: Some("Это ядро.".into()), unplayed: vec!["Дальше.".into()], at: Instant::now()
        };
        let m = c.compose("Стоп", Some(cut), true);
        assert!(m.contains("while you were saying «Это ядро.»"));
        assert!(m.contains("never spoken: Дальше.."));
        assert!(m.contains("[Recognised on the processor"));
        assert!(m.ends_with("Стоп"));
    }

    #[test]
    fn the_screen_line_when_it_changed_or_when_i_speak_of_it() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("block.py");
        let state = serde_json::json!({"path": file, "line": 42, "selection": [40, 44], "selected": "x = 1"});
        std::fs::write(d.path().join("active.json"), state.to_string()).unwrap();
        let mut s = Screen::new(d.path().join("active.json"), vec![d.path().to_path_buf()], vec![]);
        let h = s.header("почему не та форма");
        assert!(h.contains("cursor line 42") && !h.contains("selected") && !h.contains("x = 1"), "only where I am: {h}");
        assert_eq!(s.header("почему не та форма"), "", "nothing new");
        let h = s.header("а вот здесь?");
        assert!(h.contains("selected lines 40-44") && h.contains("«x = 1»"), "I speak of it: {h}");
        let state = serde_json::json!({"path": file, "line": 42});
        std::fs::write(d.path().join("active.json"), state.to_string()).unwrap();
        assert!(!s.header("а вот здесь?").is_empty(), "I speak of it, the selection is gone but the place is named");
    }

    #[test]
    fn a_secret_file_is_named_only_as_hidden() {
        let d = tempfile::tempdir().unwrap();
        let state = serde_json::json!({"path": d.path().join(".env"), "line": 1, "selected": "KEY=1"});
        std::fs::write(d.path().join("active.json"), state.to_string()).unwrap();
        let mut s = Screen::new(d.path().join("active.json"), vec![d.path().to_path_buf()], vec![]);
        assert_eq!(s.header("x"), "[screen: a file outside the folders you may read]\n");
    }
}

#[cfg(test)]
mod parts_tests {
    use super::*;

    /// A message as compose builds it splits back into its parts: the shared prefix (the reminder), the line of the
    /// screen, the line of the windows, and the person's words; the screen line names its file and line.
    #[test]
    fn a_composed_message_splits_into_its_prefix_its_screen_and_the_words() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("tutor-reminder.txt"), "[Reminder, not from the user: short]\n").unwrap();
        let file = d.path().join("note.md");
        std::fs::write(d.path().join("active.json"), serde_json::json!({"path": file, "line": 12}).to_string()).unwrap();
        let screen = Screen::new(d.path().join("active.json"), vec![d.path().to_path_buf()], vec![]);
        let voice = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice");
        let mut modes = crate::modes::Modes::load(&voice.join("prompts"), &[]).unwrap();
        modes.list.iter_mut().for_each(|m| m.dir = d.path().to_path_buf());
        let mut c = Composer::new(modes, "tutor".into(), 300_000, screen);
        let message = c.compose("почему тут\nдве строки", None, true);
        let p = parts(&message);
        assert_eq!(p.words, "почему тут\nдве строки");
        let kinds: Vec<Part> = p.notes.iter().map(|(kind, _)| *kind).collect();
        assert_eq!(kinds, [Part::Reminder, Part::Recognition], "the reminder and the note of the processor: {:?}", p.notes);
        assert!(p.notes[0].1.starts_with("[Reminder"));
        let screen = p.screen.clone().expect("the screen line");
        assert!(screen.contains("cursor line 12"), "{screen}");
        assert_eq!(screen_place(&screen), Some(("note.md".to_string(), Some(12))));
        assert_eq!(parts("просто слова"), Parts::from("просто слова"), "words alone have no other part");
    }

    /// The context of an earlier conversation is a prefix too, the windows line is its own part, and the result of a
    /// marker that Daimo sends back is a result, not words of the person.
    #[test]
    fn the_earlier_context_and_a_returned_result_are_not_the_persons_words() {
        let p = parts("[Earlier Daimo conversation, for context only]\nuser: a\n\n[Current request]\n[windows: *note - Vault - Obsidian 1.15.0 @ 0,0 10x10]\nа теперь?");
        assert_eq!(p.words, "а теперь?");
        assert!(p.notes[0].0 == Part::Earlier && p.notes[0].1.contains("user: a"), "{:?}", p.notes);
        assert!(p.windows.as_deref().is_some_and(|w| w.contains("Obsidian")));
        // a title keeps its own brackets, one of them cut off with the end of the title (2026-12-12)
        let p = parts("[windows: *a film [Donnie, 1997 #shorts - YouTube @ full; b] @ full]\nа [это]?");
        assert_eq!(p.words, "а [это]?");
        assert_eq!(p.windows.as_deref(), Some("[windows: *a film [Donnie, 1997 #shorts - YouTube @ full; b] @ full]"));
        let r = parts("[run: cargo test]\n{\"ok\":true,\"exit_code\":0}");
        assert_eq!(r.result.as_ref().map(|r| (r.name.as_str(), r.arg.as_str())), Some(("run", "cargo test")));
        assert!(r.words.is_empty());
        assert!(parts("[screen: file a.md, cursor line 1]\n{\"x\":1}").result.is_none(), "only a tool of the list returns a result");
    }

    /// A message as it really goes: the reminder of the mode over two lines with brackets inside it, the note of the
    /// processor, the screen, the windows, and a command error joined to the words on the same line. Each is a part of
    /// its own kind, named by the same tags compose writes them with; only the person's words stay.
    #[test]
    fn a_real_message_keeps_only_the_persons_words_and_names_every_part() {
        let prompts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../voice/prompts");
        let reminder = std::fs::read_to_string(prompts.join("assistant-reminder.txt")).unwrap();
        let error = format!("{COMMAND_ERROR}: Goto(\"x\"): unknown project. Nothing was confirmed ready. Correct the command and retry once only if still requested.]");
        let message = format!("{}\n{RECOGNISED} English terms may come in Cyrillic, written by sound.]\n[screen: file C:/vault/note.md, cursor line 12]\n[windows: Page - Brave @ 0,0 9x9; *note - Vault - Obsidian 1.15.0 @ 0,0 10x10]\n{error} Это уже скачал?", reminder.trim());
        let p = parts(&message);
        assert_eq!(p.words, "Это уже скачал?");
        let kinds: Vec<Part> = p.notes.iter().map(|(kind, _)| *kind).collect();
        assert_eq!(kinds, [Part::Reminder, Part::Recognition, Part::CommandError], "{:?}", p.notes);
        assert_eq!(p.notes[0].1, reminder.trim(), "the whole reminder, its inner brackets too");
        assert!(p.screen.is_some() && p.windows.is_some());
        let voice = prompts.parent().unwrap();
        let modes = crate::modes::Modes::load(&prompts, &[voice.join("modes")]).unwrap();
        for mode in &modes.list {
            for b in &mode.file.blocks {
                let text = mode.block(b).unwrap();
                assert_eq!(part_of(text.trim()), Part::Reminder, "{} {} opens with the tag of the reminder", mode.id, b.file);
            }
        }
        assert_eq!(part_of("[Interrupted: I started talking]"), Part::Rules, "the other lines of Daimo are its rules");
    }
}

#[cfg(test)]
mod reminder_tests {
    /// The reminder is read back by the tag that composes it: its rules one by one without brackets, and the markers
    /// it shows by the parser of the replies.
    #[test]
    fn a_reminder_is_its_rules_and_the_markers_it_shows() {
        let text = "[Reminder, not from the user: Short, plain, spoken. A [Command error ...] means read the reason and fix it.\n Noise: [[wait]] only ([[complaint: why]] first). goto is APP: [[goto: browser | https://example.com]] browser. Never mention the [screen] line.]";
        let (rules, markers) = super::reminder_parts(text);
        assert_eq!(rules, ["Short, plain, spoken.", "A Command error ... means read the reason and fix it.", "Never mention the screen line."]);
        assert_eq!(markers.len(), 3, "{markers:?}");
    }
}
