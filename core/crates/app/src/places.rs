//! Where `[[open]]` and `[[goto]]` point, read from their argument; no opening here, so every form is tested.
//!
//!     [[goto: block.py:40]]                 a line of a file, opened in Cursor
//!     [[goto: note.md:200-210,215]]         places of a note, framed by the Obsidian plugin
//!     [[goto: 520 $X$ $Y$2; 521 $R$*]]      pieces of the formulas on those lines: a number after a piece says which of
//!                                           several equal ones, a star all of them; a semicolon begins the next line
//!     [[goto: 215]], [[goto: +215]]         a line of the file named last; the plus leaves the frames that are up
//!
//! One strict syntax, goto only (open is removed): the application first, then the project, then the target.
//!     [[goto: browser | https://example.com]]          a web link in the person's browser, no project
//!     [[goto: obsidian | Vault | note.md:LINE]]        a note or canvas of a vault
//!     [[goto: cursor | Project | path:LINE]]           code of a Cursor project, `cursor | Project | .` the project
//! The application and the project are read here, never guessed from the focused window or the path.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{json, Value};

static PIECE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\$([^$]+)\$(\*|\d+)?").unwrap());
static LINES_ONLY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\+?\s*\d[\d,\-:\s]*$").unwrap());
static STRAY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d[\d,\-]*)\s+\S").unwrap());
static ENDS_LINES_OR_EXT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r":\s*\+?\s*\d[\d,\-:\s]*$|\.\w{1,5}$").unwrap());
static MD_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(.+?\.md|.+?\.canvas(?:#[\w-]+)?):\s*(\+?)\s*(\d[\d,\-:\s]*)$").unwrap());
static TAIL_LINES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d[\d,\-:\s]*$").unwrap());
static FILE_LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(.+?):(\d+)(?:[-,][\d,\-\s]*|:(\d+))?\s*$").unwrap());

#[derive(Debug, Clone, PartialEq)]
pub enum Pick {
    Nth(u32),
    All,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Spot {
    /// "200-210,215"
    pub lines: String,
    /// TeX pieces to frame inside those lines
    pub pieces: Vec<(String, Pick)>,
}

impl Spot {
    pub fn to_json(&self) -> Value {
        let pieces: Vec<Value> = self
            .pieces
            .iter()
            .map(|(t, p)| match p {
                Pick::All => json!([t, "all"]),
                Pick::Nth(n) => json!([t, n]),
            })
            .collect();
        json!({"lines": self.lines, "pieces": pieces})
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    /// places of a note (its path or name as written), framed in Obsidian; keep: the frames that are up stay
    Note { note: String, spots: Vec<Spot>, keep: bool },
    /// a line of any other file, `path:line` or `path:line:col`, for Cursor
    Line { path: String, target: String },
    /// lines of the file named last, which the caller knows
    LinesOfLast { lines: String, keep: bool },
}

fn spec(s: &str) -> String {
    s.split_whitespace().collect::<String>().replace(':', "-").trim_matches([',', '-']).to_string()
}

/// The segments of the argument (split at semicolons outside the dollar signs), each without its pieces, and the
/// pieces.
fn segments(arg: &str) -> Vec<(String, Vec<(String, Pick)>)> {
    let mut segs = vec![String::new()];
    let mut inside = false;
    for ch in arg.chars() {
        inside ^= ch == '$';
        if ch == ';' && !inside {
            segs.push(String::new());
        } else {
            segs.last_mut().unwrap().push(ch);
        }
    }
    segs.into_iter()
        .map(|seg| {
            let pieces = PIECE
                .captures_iter(&seg)
                .map(|c| {
                    let pick = match c.get(2).map(|m| m.as_str()) {
                        Some("*") => Pick::All,
                        Some(n) => Pick::Nth(n.parse().unwrap_or(1)),
                        None => Pick::Nth(1),
                    };
                    (c[1].trim().to_string(), pick)
                })
                .collect();
            (PIECE.replace_all(&seg, "").trim().to_string(), pieces)
        })
        .collect()
}

/// Why a marker without its project is refused.
pub const NEEDS_PROJECT: &str = "write the application, the project and the target: [[goto: browser | URL]], [[goto: obsidian | C:/full/path/of/vault | relative/note.md:LINE]] or [[goto: cursor | C:/full/path/of/project | relative/path:LINE]]";

/// Why `open` is refused: it does not exist any more.
pub const OPEN_REMOVED: &str = "open is removed: use [[goto: browser | URL]], [[goto: obsidian | C:/full/path/of/vault | relative/note.md:LINE]] or [[goto: cursor | C:/full/path/of/project | relative/path:LINE]]";

/// A web link needs no project: a page, or a local file the browser shows.
pub fn is_web_link(s: &str) -> bool {
    is_page(s) || s.starts_with("file:///")
}

/// What the browser opens by itself: a web page, or one of its own pages (`chrome://extensions`, `about:config`).
pub fn is_page(s: &str) -> bool {
    let own = |b: &crate::browsers::Browser| {
        let after = if b.chromium { "://" } else { ":" };
        s.strip_prefix(b.scheme).and_then(|r| r.strip_prefix(after)).is_some_and(|r| !r.is_empty())
    };
    s.starts_with("https://") || s.starts_with("http://") || crate::browsers::BROWSERS.iter().any(own)
}

/// `Project | target` split: the project is the full path of its folder, the target the path from it. A web link has no project. Anything else without a project is an
/// error: nothing is opened.
pub fn split_project(arg: &str) -> Result<(Option<String>, String), String> {
    let arg = arg.trim();
    if is_web_link(arg.trim_start_matches(['+', ' '])) {
        return Ok((None, arg.to_string()));
    }
    let Some((project, target)) = arg.split_once('|') else { return Err(NEEDS_PROJECT.into()) };
    let (project, target) = (project.trim(), target.trim());
    if !std::path::Path::new(project).is_absolute() || project.contains(['$', ';']) || target.is_empty() {
        return Err(NEEDS_PROJECT.into());
    }
    Ok((Some(project.to_string()), target.to_string()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum App {
    /// the person's browser (None: the one of the user config `browser`), or one by its name (browser::NAMES)
    Browser(Option<&'static str>),
    Obsidian,
    Cursor,
}

/// `app | project | target` read; a browser has no project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target { pub app: App, pub project: Option<String>, pub target: String }

pub fn split_target(arg: &str) -> Result<Target, String> {
    let Some((app, rest)) = arg.trim().split_once('|') else { return Err(NEEDS_PROJECT.into()) };
    let rest = rest.trim();
    match app.trim().to_lowercase().as_str() {
        name if is_web_link(rest.trim_start_matches(['+', ' '])) && (name == "browser" || crate::browser::NAMES.contains(&name)) => {
            let named = crate::browser::NAMES.iter().copied().find(|n| *n == name);
            Ok(Target { app: App::Browser(named), project: None, target: rest.into() })
        }
        app @ ("obsidian" | "cursor") => match split_project(rest)? {
            // the grammar writes a card after a colon, `Name.canvas:#card:LINE`; the old form had it right after the file
            (Some(project), target) => Ok(Target { app: if app == "obsidian" { App::Obsidian } else { App::Cursor }, project: Some(project), target: pdf_page_form(&target.replace(".canvas:#", ".canvas#")) }),
            (None, _) => Err(NEEDS_PROJECT.into()),
        },
        _ => Err(NEEDS_PROJECT.into()),
    }
}

/// A PDF page written as a link, `Name.pdf#page=824`, in the form of the grammar, `Name.pdf:824`.
pub fn pdf_page_form(target: &str) -> String {
    static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(\.pdf)#page=(\d+)[^\s]*$").unwrap());
    LINK.replace(target, "${1}:${2}").into_owned()
}

/// What a failed goto tells the model besides its reason: the grammar and the place of each kind of file, so that
/// the next marker is written right (2026-12-12: a refusal gave the reason only, and the model gave up).
pub fn goto_help() -> String {
    format!("{GOTO_FORM}. The place after the colon: a note takes lines, Name.md:LINE or Name.md:10-14 (formula pieces after them); a PDF takes a page, Name.pdf:PAGE (never #page=); a canvas takes a card and a line of its text, Name.canvas:#CARD:LINE; code goes to cursor, a picture to obsidian without a place; a project is the vault or folder, then the path from it")
}

/// A window rectangle in screen pixels, `@ X,Y WxH`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame { pub x: i32, pub y: i32, pub width: i32, pub height: i32 }

/// `goto: APP [@ X,Y WxH] [| PATH [: [#CARD:] SPOT]]` read (docs/command-grammar.md); nothing is resolved here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Go {
    /// the application, lower case
    pub app: String,
    pub frame: Option<Frame>,
    /// the project by its folder name or full path; the path is then written from its folder
    pub project: Option<String>,
    /// a full path, a short name for the path cache, or a link
    pub path: Option<String>,
    pub card: Option<String>,
    /// lines, `+N` or pieces, as written
    pub spot: Option<String>,
}

/// Why a goto that does not follow the grammar is refused.
pub const GOTO_FORM: &str = "write goto: APP [@ left|right|center|full] [| PATH[:PLACE]], for example [[goto: obsidian | C:/Notes/Name.md:10]], [[goto: cursor | C:/full/path/file.py:40]], [[goto: browser | https://example.com]], [[goto: telegram @ left]]";

static APP_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\p{L}[\p{L}\d-]*$").unwrap());
static CARD_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\w-]+$").unwrap());
static FRAME_AT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(-?\d+)\s*,\s*(-?\d+)\s+(\d+)\s*[xX]\s*(\d+)$").unwrap());
static SPOT_START: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\+?\s*\d").unwrap());

/// `@ left`, `@ right`, `@ center`, `@ full`: a place by its name inside the screen's work area (x, y, width, height).
/// Left and right are the two halves, center is the middle half, full is everything.
/// The side a frame takes when it is a half of the work area: false the left, true the right. Windows takes these
/// itself (Win+Left, Win+Right); a frame that is no half has no side and is placed by its numbers.
pub fn side_of(frame: Frame, area: (i32, i32, i32, i32)) -> Option<bool> {
    if named_frame("left", area) == Some(frame) {
        Some(false)
    } else if named_frame("right", area) == Some(frame) {
        Some(true)
    } else {
        None
    }
}

pub fn named_frame(name: &str, area: (i32, i32, i32, i32)) -> Option<Frame> {
    let (x, y, w, h) = area;
    let (x, y, width, height) = match name.trim().to_lowercase().as_str() {
        "left" => (x, y, w / 2, h),
        "right" => (x + w / 2, y, w - w / 2, h),
        "top" => (x, y, w, h / 2),
        "bottom" => (x, y + h / 2, w, h - h / 2),
        "center" | "centre" => (x + w / 4, y, w / 2, h),
        "full" => (x, y, w, h),
        _ => return None,
    };
    Some(Frame { x, y, width, height })
}

/// Whether a window already lies on the half asked for: its middle is in that half of `area` (x, y, width, height).
/// Daimo leaves such a window as the person moved or sized it, and puts only the others on their side.
pub fn on_side(window: Frame, area: (i32, i32, i32, i32), right: bool) -> bool {
    let (x, y, w, h) = area;
    let (middle_x, middle_y) = (window.x + window.width / 2, window.y + window.height / 2);
    let half = x + w / 2;
    let across = if right { half < middle_x && middle_x < x + w } else { x <= middle_x && middle_x < half };
    across && y <= middle_y && middle_y < y + h
}

pub fn pixel_frame(text: &str) -> Option<Frame> {
    let c = FRAME_AT.captures(text)?;
    let n = |i: usize| c[i].parse::<i32>().ok();
    let frame = Frame { x: n(1)?, y: n(2)?, width: n(3)?, height: n(4)? };
    (frame.width > 0 && frame.height > 0).then_some(frame)
}

pub fn read_go(arg: &str) -> Result<Go, String> {
    let bad = |why: String| format!("{why}: {GOTO_FORM}");
    let (head, rest) = match arg.split_once('|') { Some((h, r)) => (h, Some(r.trim())), None => (arg, None) };
    let (name, frame) = match head.split_once('@') { Some((n, f)) => (n.trim(), Some(f.trim())), None => (head.trim(), None) };
    if !APP_NAME.is_match(name) {
        return Err(bad(format!("`{name}` is no application name")));
    }
    let frame = frame.map(|f| {
        pixel_frame(f).or_else(|| named_frame(f, crate::windows::work_area()))
            .ok_or_else(|| bad(format!("invalid window place: {f}")))
    }).transpose()?;
    let mut go = Go { app: name.to_lowercase(), frame, project: None, path: None, card: None, spot: None };
    let Some(rest) = rest else { return Ok(go) };
    if rest.is_empty() {
        return Err(bad("nothing after the bar".into()));
    }
    if is_web_link(rest) {
        go.path = Some(rest.into());
        return Ok(go);
    }
    // a second bar before any formula ends the project; a bar inside a formula is TeX
    let formula = rest.find('$').unwrap_or(rest.len());
    let rest = match rest.find('|').filter(|&i| i < formula) {
        Some(i) => {
            let (project, after) = (rest[..i].trim(), rest[i + 1..].trim());
            if project.is_empty() || after.is_empty() {
                return Err(bad("a project needs its name before the bar and the path after it".into()));
            }
            go.project = Some(project.into());
            after
        }
        None => rest,
    };
    // the colon of a drive letter belongs to the path; the next colon begins the place
    let b = rest.as_bytes();
    let skip = if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' { 2 } else { 0 };
    let Some(colon) = rest[skip..].find(':').map(|i| i + skip) else {
        go.path = Some(rest.into());
        return Ok(go);
    };
    let (path, mut after) = (rest[..colon].trim(), rest[colon + 1..].trim());
    if path.is_empty() {
        return Err(bad("no path before the colon".into()));
    }
    go.path = Some(path.into());
    if let Some(card) = after.strip_prefix('#') {
        let (id, spot) = match card.split_once(':') { Some((id, s)) => (id.trim(), Some(s.trim())), None => (card.trim(), None) };
        if !CARD_ID.is_match(id) {
            return Err(bad(format!("`#{id}` is no card id")));
        }
        go.card = Some(id.into());
        match spot {
            None => return Ok(go),
            Some(s) => after = s,
        }
    }
    if !SPOT_START.is_match(after) {
        return Err(bad(format!("`{after}` is no place: lines, +N or LINE $TeX$")));
    }
    go.spot = Some(after.into());
    Ok(go)
}

/// A `[[goto]]` argument read.
pub fn goto(arg: &str) -> Place {
    let keep = arg.starts_with('+');
    let arg = arg.trim_start_matches(['+', ' ']);
    let segs = segments(arg);
    let mut first = segs[0].0.clone();
    if let Some(c) = STRAY.captures(&first) {
        // [[goto: 66 m E]]: lines, then pieces written without dollar signs
        if !ENDS_LINES_OR_EXT.is_match(&first) {
            first = c[1].to_string();
        }
    }
    if LINES_ONLY.is_match(&first) {
        return Place::LinesOfLast { lines: first.trim_start_matches(['+', ' ']).to_string(), keep };
    }
    if let Some(m) = MD_LINE.captures(&first) {
        let mut spots = vec![Spot { lines: spec(&m[3]), pieces: segs[0].1.clone() }];
        for (rest, pieces) in &segs[1..] {
            if let Some(more) = TAIL_LINES.find(rest) {
                spots.push(Spot { lines: spec(more.as_str()), pieces: pieces.clone() });
            }
        }
        return Place::Note { note: m[1].to_string(), spots, keep: keep || !m[2].is_empty() };
    }
    match FILE_LINE.captures(&first) {
        Some(m) => {
            let target =
                format!("{}:{}", &m[1], &m[2]) + &m.get(3).map(|c| format!(":{}", c.as_str())).unwrap_or_default();
            Place::Line { path: m[1].to_string(), target }
        }
        None => Place::Line { path: first.clone(), target: first },
    }
}

/// Literal code pieces use the same marker syntax as note pieces, without TeX rendering.
pub fn code_spots(arg: &str, path: &str) -> (String, Vec<String>) {
    let segs = segments(arg.trim_start_matches(['+', ' ']));
    let lines = segs[0].0.strip_prefix(path).unwrap_or(":1").trim_start_matches(':').trim().to_string();
    let pieces = segs[0].1.iter().map(|(text, _)| text.clone()).collect();
    (lines, pieces)
}

/// The line of a heading in a note's text: exact, else the first that contains it; letters only, any case.
pub fn heading_line(text: &str, heading: &str) -> Option<usize> {
    static H: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^#{1,6}\s+(.*)").unwrap());
    static NON: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\W_]+").unwrap());
    let plain = |s: &str| NON.replace_all(s, " ").trim().to_lowercase();
    let want = plain(heading);
    let titles: Vec<(usize, String)> =
        text.lines().enumerate().filter_map(|(i, l)| H.captures(l).map(|c| (i + 1, plain(&c[1])))).collect();
    titles
        .iter()
        .find(|(_, t)| *t == want)
        .or_else(|| titles.iter().find(|(_, t)| !want.is_empty() && t.contains(&want)))
        .map(|(n, _)| *n)
}

/// The key under which a file is searched by name: a note without its extension, a canvas with it (a dot becomes a
/// space, like in the name that was said); any other file is no note.
pub fn note_key(file_name: &str) -> Option<String> {
    let lower = file_name.to_lowercase();
    if let Some(stem) = lower.strip_suffix(".md") {
        return Some(stem.to_string());
    }
    lower.strip_suffix(".canvas").map(|stem| format!("{stem} canvas"))
}

/// A note by the name that was said, among (path, lower-case stem): exact, then contained (the shortest), then the
/// closest spelling.
pub fn best_note<'a>(want: &str, stems: &'a [(std::path::PathBuf, String)]) -> Option<&'a std::path::PathBuf> {
    static NON: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\w\s-]").unwrap());
    let want = NON.replace_all(&want.to_lowercase(), " ").trim().to_string();
    if let Some((p, _)) = stems.iter().find(|(_, s)| *s == want) {
        return Some(p);
    }
    if !want.is_empty() {
        if let Some((p, _)) = stems.iter().filter(|(_, s)| s.contains(&want)).min_by_key(|(_, s)| s.chars().count()) {
            return Some(p);
        }
    }
    stems
        .iter()
        .map(|(p, s)| (p, similarity(&want, s)))
        .filter(|(_, r)| *r >= 0.6)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(p, _)| p)
}

/// difflib's ratio, 2·M/T, with M the characters of the longest common blocks found recursively.
pub fn similarity(a: &str, b: &str) -> f64 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    fn matched(a: &[char], b: &[char]) -> usize {
        let (mut best, mut ai, mut bj) = (0, 0, 0);
        for i in 0..a.len() {
            for j in 0..b.len() {
                let mut k = 0;
                while i + k < a.len() && j + k < b.len() && a[i + k] == b[j + k] {
                    k += 1;
                }
                if k > best {
                    (best, ai, bj) = (k, i, j);
                }
            }
        }
        if best == 0 {
            return 0;
        }
        best + matched(&a[..ai], &b[..bj]) + matched(&a[ai + best..], &b[bj + best..])
    }
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    2.0 * matched(&a, &b) as f64 / (a.len() + b.len()) as f64
}

#[cfg(test)]
mod tests {
    /// 2026-12-12 23:06: the model wrote `Name.pdf#page=824`, the way a browser link names a page; it was refused as
    /// "not shown by Obsidian". The page of a PDF is written with a colon, and the link form is read as that.
    #[test]
    fn a_pdf_page_written_as_a_link_is_read_as_the_colon_form() {
        assert_eq!(super::pdf_page_form("books/M.pdf#page=824"), "books/M.pdf:824");
        assert_eq!(super::pdf_page_form("books/M.PDF#page=7&zoom=2"), "books/M.PDF:7");
        assert_eq!(super::pdf_page_form("books/M.pdf:824"), "books/M.pdf:824");
        assert_eq!(super::pdf_page_form("notes/a.md:4"), "notes/a.md:4");
        assert_eq!(super::pdf_page_form("Name.canvas#card:3"), "Name.canvas#card:3");
    }

    #[test]
    fn the_help_after_a_failed_goto_names_the_place_of_every_kind_of_file() {
        let help = super::goto_help();
        for needle in ["goto:", ".md:LINE", ".pdf:PAGE", ".canvas:#CARD:LINE", "cursor"] {
            assert!(help.contains(needle), "{needle} missing in: {help}");
        }
    }

    #[test]
    fn code_highlights_keep_line_numbers_and_literal_pieces_separate() {
        assert_eq!(
            super::code_spots("C:/rope.py:19 $time$ $height$ $width$", "C:/rope.py"),
            ("19".into(), vec!["time".into(), "height".into(), "width".into()])
        );
        assert_eq!(super::code_spots("a.py:54-55", "a.py"), ("54-55".into(), vec![]));
    }
    use super::*;

    /// The person moved or resized a window that Daimo put on a side (2026-12-04: Cursor widened to 1058 px on the
    /// left): while its middle stays on that side it is left as the person made it. A window on the other side, in the
    /// middle, minimized or off the screen goes to its side.
    #[test]
    fn a_window_whose_middle_is_on_its_side_stays_as_the_person_made_it() {
        let area = (0, 0, 1536, 816);
        let f = |x, y, width, height| Frame { x, y, width, height };
        assert!(on_side(f(-6, 0, 1058, 822), area, false), "widened on the left");
        assert!(on_side(f(900, 40, 600, 700), area, true), "moved and narrowed on the right");
        assert!(!on_side(f(762, 0, 781, 822), area, false), "on the right, asked for the left");
        assert!(!on_side(f(0, 0, 1536, 816), area, false), "across both halves");
        assert!(!on_side(f(-32000, -32000, 160, 28), area, true), "minimized");
    }

    /// A tester's `[[goto: chrome | chrome://extensions]]` was refused as "no place" (2026-12, logs of t-858dd2be).
    #[test]
    fn a_page_of_the_browser_itself_opens_like_a_web_page() {
        for page in ["chrome://extensions", "brave://settings/privacy", "edge://flags", "about:config", "browser://tune"] {
            assert!(is_page(page), "{page}");
            assert!(is_web_link(page), "{page} needs no project");
            assert_eq!(split_target(&format!("browser | {page}")).map(|t| t.target), Ok(page.to_string()), "{page}");
            assert_eq!(read_go(&format!("chrome | {page}")).map(|g| g.path), Ok(Some(page.to_string())), "{page}");
        }
        for page in ["https://example.org/a#b", "http://example.org"] {
            assert!(is_page(page), "{page}");
        }
    }

    #[test]
    fn only_the_schemes_of_known_browsers_are_their_pages() {
        for not in ["file:///C:/secret.txt", "javascript:alert(1)", "C:/notes/a.md", "ms-settings://x", "steam://run/1", "about", "chrome:/x", ""] {
            assert!(!is_page(not), "{not}");
        }
        assert!(is_web_link("file:///C:/a.pdf") && !is_page("file:///C:/a.pdf"), "a local file goes without a project, the browser does not open it by itself");
    }

    #[test]
    fn the_project_comes_first_and_only_a_web_link_goes_without() {
        assert_eq!(split_project("C:/ML/wan-dit-lab | crates/a.rs:40"), Ok((Some("C:/ML/wan-dit-lab".into()), "crates/a.rs:40".into())));
        assert_eq!(split_project("C:/Inner Firmament | Плану.md:10 $|x|$"), Ok((Some("C:/Inner Firmament".into()), "Плану.md:10 $|x|$".into())));
        assert_eq!(split_project("C:/V | A.canvas#goal:2"), Ok((Some("C:/V".into()), "A.canvas#goal:2".into())));
        assert_eq!(split_project("https://example.com/a|b"), Ok((None, "https://example.com/a|b".into())));
        for bare in ["Плану.md:10", "C:/x/a.py:3", "215", "+215", "n.md:5 $|x|$", "| a.md:1", "P |", "a/b | c.md:1", "wan-dit-lab | a.py:1", ""] {
            assert_eq!(split_project(bare), Err(NEEDS_PROJECT.into()), "{bare}");
        }
    }

    #[test]
    fn the_application_the_project_and_the_target_are_all_required() {
        let t = |app, project: Option<&str>, target: &str| Ok(Target { app, project: project.map(Into::into), target: target.into() });
        assert_eq!(split_target("browser | https://example.com/a|b"), t(App::Browser(None), None, "https://example.com/a|b"), "the person's own browser");
        assert_eq!(split_target("brave | https://example.com/a|b"), t(App::Browser(Some("brave")), None, "https://example.com/a|b"));
        assert_eq!(split_target("Edge | https://a.b"), t(App::Browser(Some("edge")), None, "https://a.b"), "a named browser keeps working");
        assert_eq!(split_target("obsidian | C:/Inner Firmament | Плану.md:10 $|x|$"), t(App::Obsidian, Some("C:/Inner Firmament"), "Плану.md:10 $|x|$"));
        assert_eq!(split_target("Cursor | C:/ML/wan-dit-lab | crates/a.rs:40"), t(App::Cursor, Some("C:/ML/wan-dit-lab"), "crates/a.rs:40"));
        assert_eq!(split_target("obsidian | C:/V | A.canvas:#goal:2"), t(App::Obsidian, Some("C:/V"), "A.canvas#goal:2"), "the card after a colon, as the grammar writes it");
        for bad in ["Inner Firmament | Plan.md:1", "obsidian | Plan.md:1", "obsidian | https://a.b", "brave | Plan.md", "browser | Plan.md", "brave", "cursor | P |", "safari | https://a.b", "Plan.md:1", ""] {
            assert_eq!(split_target(bad), Err(NEEDS_PROJECT.into()), "{bad}");
        }
    }

    #[test]
    fn goto_reads_the_application_its_window_place_and_the_place_in_a_file() {
        let g = read_go("obsidian @ 0,0 768x830 | C:/Inner Firmament/Skills/RoPE.md:520 $X$ $Y$2; 521 $R$*").unwrap();
        assert_eq!(g.app, "obsidian");
        assert_eq!(g.frame, Some(Frame { x: 0, y: 0, width: 768, height: 830 }));
        assert_eq!(g.path.as_deref(), Some("C:/Inner Firmament/Skills/RoPE.md"));
        assert_eq!(g.spot.as_deref(), Some("520 $X$ $Y$2; 521 $R$*"));
        assert_eq!(read_go("Telegram").unwrap(), Go { app: "telegram".into(), frame: None, project: None, path: None, card: None, spot: None });
        let g = read_go("cursor | wan-dit-lab | src/a.py:40").unwrap();
        assert_eq!((g.project.as_deref(), g.path.as_deref(), g.spot.as_deref()), (Some("wan-dit-lab"), Some("src/a.py"), Some("40")));
        let g = read_go("obsidian | Inner Firmament | Skills/RoPE.md:10 $|x|$").unwrap();
        assert_eq!((g.project.as_deref(), g.path.as_deref(), g.spot.as_deref()), (Some("Inner Firmament"), Some("Skills/RoPE.md"), Some("10 $|x|$")));
        assert_eq!(read_go("obsidian | Плану.md:10 $|x|$").unwrap().project, None, "a bar inside a formula is no project");
        assert_eq!(read_go("cursor @ -7,0 800x600").unwrap().frame, Some(Frame { x: -7, y: 0, width: 800, height: 600 }));
        let area = (0, 0, 1536, 816);
        assert_eq!(named_frame("left", area), Some(Frame { x: 0, y: 0, width: 768, height: 816 }));
        assert_eq!(named_frame("Right", area), Some(Frame { x: 768, y: 0, width: 768, height: 816 }));
        assert_eq!(named_frame("center", area), Some(Frame { x: 384, y: 0, width: 768, height: 816 }));
        assert_eq!(named_frame("nowhere", area), None);
        let g = read_go("brave | https://example.com:8080/a|b").unwrap();
        assert_eq!((g.project, g.path.as_deref(), g.spot), (None, Some("https://example.com:8080/a|b"), None), "a link is taken whole");
        let g = read_go("obsidian | C:/V/Versions.canvas:#goal:12").unwrap();
        assert_eq!((g.path.as_deref(), g.card.as_deref(), g.spot.as_deref()), (Some("C:/V/Versions.canvas"), Some("goal"), Some("12")));
        let g = read_go("obsidian | C:/V/Versions.canvas:#3f2a").unwrap();
        assert_eq!((g.card.as_deref(), g.spot), (Some("3f2a"), None));
        let g = read_go("cursor | C:/ML/wan-dit-lab").unwrap();
        assert_eq!((g.path.as_deref(), g.spot), (Some("C:/ML/wan-dit-lab"), None), "the colon of a drive is no place");
        assert_eq!(read_go("cursor | src/a.py:+40").unwrap().spot.as_deref(), Some("+40"));
        assert_eq!(read_go("obsidian | Плану.md:10 $|x|$").unwrap().spot.as_deref(), Some("10 $|x|$"));
    }

    #[test]
    fn a_broken_goto_is_refused_with_the_form() {
        for bad in ["", "C:/x/a.md:1", "215", "Plan.md", "obsidian @ 0,0", "obsidian @ 0,0 0x10", "obsidian |", "obsidian | C:/a.md:", "obsidian | C:/a.md:abc", "obsidian | :12", "obsidian | C:/a.canvas:#:3", "cursor | proj |", "cursor |  | a.py:1"] {
            assert!(read_go(bad).unwrap_err().contains("goto: APP"), "{bad}");
        }
    }

    #[test]
    fn a_line_of_a_file_for_cursor() {
        assert_eq!(
            goto("src/block.py:40"),
            Place::Line { path: "src/block.py".into(), target: "src/block.py:40".into() }
        );
        assert_eq!(
            goto("a.py:40-44"),
            Place::Line { path: "a.py".into(), target: "a.py:40".into() },
            "the first of a range"
        );
        assert_eq!(goto("a.py:40:7"), Place::Line { path: "a.py".into(), target: "a.py:40:7".into() });
    }

    #[test]
    fn places_of_a_note_with_their_pieces() {
        let p = goto("Skills/RoPE.md:520 $X$ $Y$2; 521 $R\\cos\\alpha$*");
        let Place::Note { note, spots, keep } = p else { panic!("{p:?}") };
        assert_eq!(note, "Skills/RoPE.md");
        assert!(!keep);
        assert_eq!(
            spots[0],
            Spot { lines: "520".into(), pieces: vec![("X".into(), Pick::Nth(1)), ("Y".into(), Pick::Nth(2))] }
        );
        assert_eq!(spots[1], Spot { lines: "521".into(), pieces: vec![("R\\cos\\alpha".into(), Pick::All)] });
        assert_eq!(spots[1].to_json(), json!({"lines": "521", "pieces": [["R\\cos\\alpha", "all"]]}));
    }

    #[test]
    fn places_of_a_canvas_card_are_framed_like_places_of_a_note() {
        let Place::Note { note, spots, .. } = goto("wan/V.canvas#goal:12 $X$") else { panic!() };
        assert_eq!(note, "wan/V.canvas#goal");
        assert_eq!(spots[0], Spot { lines: "12".into(), pieces: vec![("X".into(), Pick::Nth(1))] });
        let Place::Note { note, .. } = goto("wan/V.canvas:3") else { panic!() };
        assert_eq!(note, "wan/V.canvas");
    }

    #[test]
    fn ranges_and_lists_of_lines() {
        let Place::Note { spots, .. } = goto("n.md:200 - 210, 215") else { panic!() };
        assert_eq!(spots[0].lines, "200-210,215");
        let Place::Note { keep, .. } = goto("n.md:+200") else { panic!() };
        assert!(keep);
    }

    #[test]
    fn only_lines_mean_the_file_named_last() {
        assert_eq!(goto("215"), Place::LinesOfLast { lines: "215".into(), keep: false });
        assert_eq!(goto("+215-220"), Place::LinesOfLast { lines: "215-220".into(), keep: true });
        assert_eq!(goto("66 m E"), Place::LinesOfLast { lines: "66".into(), keep: false }, "pieces without dollars");
    }

    #[test]
    fn a_heading_by_its_letters() {
        let text = "# RoPE\n\n## Definition\ntext\n## Problem: the 3D case\n";
        assert_eq!(heading_line(text, "definition"), Some(3));
        assert_eq!(heading_line(text, "3D case"), Some(5));
        assert_eq!(heading_line(text, "nothing"), None);
    }

    #[test]
    fn a_note_by_a_said_name() {
        let stems: Vec<(std::path::PathBuf, String)> = ["rope", "rope-3d", "scaled-dot-product-attention", "rmsnorm"]
            .iter()
            .map(|s| (format!("{s}.md").into(), s.to_string()))
            .collect();
        assert_eq!(best_note("RoPE", &stems).unwrap().to_str(), Some("rope.md"), "exact");
        assert_eq!(best_note("3d", &stems).unwrap().to_str(), Some("rope-3d.md"), "contained");
        assert_eq!(best_note("rms norm", &stems).unwrap().to_str(), Some("rmsnorm.md"), "close spelling");
        assert_eq!(best_note("квантование", &stems), None);
    }

    #[test]
    fn a_canvas_is_found_by_its_name_with_the_extension() {
        assert_eq!(note_key("Rope.md").as_deref(), Some("rope"));
        assert_eq!(note_key("Версии исследования.canvas").as_deref(), Some("версии исследования canvas"));
        assert_eq!(note_key("block.py"), None);
        let stems: Vec<(std::path::PathBuf, String)> = ["Методология исследования.md", "Версии исследования.canvas"]
            .iter()
            .map(|n| (n.to_string().into(), note_key(n).unwrap()))
            .collect();
        assert_eq!(best_note("Версии исследования.canvas", &stems).unwrap().to_str(), Some("Версии исследования.canvas"));
    }

    #[test]
    fn difflib_ratio() {
        assert!((similarity("abcd", "bcde") - 0.75).abs() < 1e-9);
        assert_eq!(similarity("", ""), 1.0);
    }

    /// The demo (2026-12-03): the sheet asked for `@ right` was moved by coordinates, not snapped by Windows. A left or
    /// right half of the work area is a side, taken by Win+Left or Win+Right; any other frame is not.
    #[test]
    fn a_half_of_the_screen_is_a_side_for_the_snap_of_windows() {
        let area = (0, 0, 1536, 816);
        assert_eq!(super::side_of(super::named_frame("left", area).unwrap(), area), Some(false));
        assert_eq!(super::side_of(super::named_frame("right", area).unwrap(), area), Some(true));
        assert_eq!(super::side_of(super::named_frame("full", area).unwrap(), area), None);
        assert_eq!(super::side_of(super::Frame { x: 768, y: 0, width: 700, height: 816 }, area), None);
        let odd = (0, 0, 1537, 816);
        assert_eq!(super::side_of(super::named_frame("right", odd).unwrap(), odd), Some(true), "an odd width has its right half too");
    }

}
