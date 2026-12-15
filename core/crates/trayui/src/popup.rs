//! The popup menu that replaces the native one: the entries of menu.rs laid out as rows (submenus open in place),
//! and the window that draws them. The layout is plain data, tested without a screen.

use std::collections::HashSet;
use std::time::Instant;

pub use crate::model::{Act, BarButton, Card, Chip, CommandCard, Control, Entry, Group, Icon, Phase, Piece, Section, Slide, Tab, Token, Window};

/// Pixel sizes at 100 % scale.
#[derive(Debug, Clone, Copy)]
pub struct Metrics {
    pub pad: i32,
    pub row_h: i32,
    pub sep_h: i32,
    pub indent: i32,
    /// the column of the check marks
    pub gutter: i32,
    /// the column of the arrow of a submenu
    pub arrow: i32,
    pub min_w: i32,
    /// the header with the animated ring and the state in words (0: none)
    pub head_h: i32,
    /// the band of a slider's track under its name
    pub slide_h: i32,
    /// a second, smaller line of a row: the name over a field, the note under a bar
    pub line2: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RowKind<C, S> {
    Item { checked: Option<bool>, enabled: bool, command: Option<C>, action: Option<(String, C)> },
    Sub { open: bool, path: String, icon: Option<Icon> },
    Slider { value: i32, min: i32, max: i32, step: i32, slide: S },
    /// the row's text is the value, `label` is its name above it
    Field { label: String, command: C },
    Progress { figure: String, permille: u16, note: String, moving: bool },
    Stage { phase: Phase, note: String },
    Note { icon: Icon },
    /// `doing`: an action going on, three dots after its words; `fold`: the path it opens by and whether its context
    /// is unfolded under it now
    Text { icon: Option<Icon>, doing: bool, fold: Option<(String, bool)> },
    Choice { command: C },
    HintFooter { secondary: (String, C), primary: (String, C) },
    /// the head of a hint: its tabs, equal in width, and the cross at the right end
    HintTabs { tabs: Vec<(String, bool, C)>, close: C },
    Separator,
    /// a setting of the page of the settings window: its name is the row's text, `about` the grey line under it
    /// `tint`: a fact of memory just written, in the colour of memory
    Setting { about: String, control: Drawn<C, S>, tint: bool },
    /// the name of a group of the page; `open`: None when its rows are always shown, else whether they are now
    Header { path: String, open: Option<bool> },
    /// the chips above a message, side by side
    Chips { chips: Vec<ChipRow> },
    /// the person's words as the main bubble: the row's text, its box in `aside`
    Bubble,
    /// words of a reply; `lead`: the first piece, with the sign of the model at its left
    Reply { lead: bool },
    /// a marker or a tool call of a reply: the row's text is its label, its box in `aside`
    /// `fold`: the path of a card that opens nothing and has its call or grammar folded under it, and whether open
    Card { icon: Icon, group: Group, result: Option<String>, pending: bool, command: Option<C>, fold: Option<(String, bool)> },
    /// a command of the grammar as a card, its box in `aside`
    Command(CommandCard),
    /// a line of the list of an opened chip: its words, and a grey note at their right (where a window stands)
    Line { note: String },
    /// «ещё N» under the first lines of an opened chip: a click shows the rest (by `path`)
    More { path: String },
}

/// A chip as laid out: its sign and words, the part of the row it takes, and for one with a whole text the path that
/// folds that text under the row and whether it is shown now.
#[derive(Debug, Clone, PartialEq)]
pub struct ChipRow {
    pub icon: Icon,
    pub label: String,
    pub span: (i32, i32),
    pub path: Option<String>,
    pub open: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row<C, S> {
    pub label: String,
    pub depth: usize,
    pub kind: RowKind<C, S>,
    pub top: i32,
    pub height: i32,
    /// on the page of the settings window, the part of the row its control or button takes, left to right
    pub aside: (i32, i32),
}

/// The rows to show: submenus whose path is in `open` show their items, indented, under them.
pub fn flatten<C: Act, S: Slide<Act = C>>(entries: &[Entry<C, S>], open: &HashSet<String>, m: &Metrics) -> Vec<Row<C, S>> {
    fn walk<C: Act, S: Slide<Act = C>>(entries: &[Entry<C, S>], prefix: &str, depth: usize, open: &HashSet<String>, out: &mut Vec<Row<C, S>>) {
        for e in entries {
            let row = |label: &str, kind| Row { label: label.into(), depth, kind, top: 0, height: 0, aside: (0, 0) };
            match e {
                // a menu draws a setting as its row alone, its buttons as rows under it: the words under it and its
                // control are the window's
                Entry::Setting { row, buttons, .. } => {
                    walk(std::slice::from_ref(row.as_ref()), prefix, depth, open, out);
                    for (words, c) in buttons {
                        out.push(Row { label: words.clone(), depth, kind: RowKind::Item { checked: None, enabled: true, command: Some(c.clone()), action: None }, top: 0, height: 0, aside: (0, 0) });
                    }
                }
                Entry::Text { label, icon } => out.push(row(label, RowKind::Text { icon: *icon, doing: false, fold: None })),
                Entry::Doing { label, icon, detail, .. } | Entry::Fold { label, icon, detail } => {
                    let steps: &[(String, bool)] = match e { Entry::Doing { steps, .. } => steps, _ => &[] };
                    let path = if prefix.is_empty() { label.clone() } else { format!("{prefix}/{label}") };
                    let is_open = open.contains(&path);
                    let fold = (!detail.is_empty() || !steps.is_empty()).then(|| (path, is_open));
                    out.push(row(label, RowKind::Text { icon: *icon, doing: matches!(e, Entry::Doing { .. }), fold }));
                    if is_open && !detail.is_empty() {
                        out.push(row(detail, RowKind::Text { icon: None, doing: false, fold: None }));
                    }
                    // the steps stand under its words: a check for each done, the dots of the one going on
                    for (step, finished) in steps.iter().filter(|_| is_open) {
                        let icon = finished.then_some(Icon::Check);
                        out.push(Row { label: step.clone(), depth: depth + 1, kind: RowKind::Text { icon, doing: !finished, fold: None }, top: 0, height: 0, aside: (0, 0) });
                    }
                }
                // a menu has no chat: a message is its words, a command its name
                Entry::Message { pieces, .. } => out.extend(pieces.iter().map(|p| match p {
                    Piece::Text(t) => row(t, RowKind::Text { icon: None, doing: false, fold: None }),
                    Piece::Card(c) => row(&c.label, RowKind::Text { icon: Some(c.icon), doing: false, fold: None }),
                })),
                Entry::Command(c) => out.push(row(&c.name, RowKind::Text { icon: None, doing: false, fold: None })),
                Entry::Choice { label, command } => out.push(row(label, RowKind::Choice { command: command.clone() })),
                Entry::HintFooter { secondary, primary } => out.push(row("", RowKind::HintFooter {
                    secondary: secondary.clone(),
                    primary: primary.clone(),
                })),
                Entry::HintTabs { tabs, close } => out.push(row("", RowKind::HintTabs { tabs: tabs.clone(), close: close.clone() })),
                Entry::Separator => out.push(row("", RowKind::Separator)),
                Entry::Item { label, checked, enabled, command, action } => out.push(row(
                    label,
                    RowKind::Item { checked: *checked, enabled: *enabled, command: command.clone(), action: action.clone() },
                )),
                Entry::Slider { label, value, min, max, step, slide } => out.push(row(
                    label,
                    RowKind::Slider { value: *value, min: *min, max: *max, step: *step, slide: *slide },
                )),
                Entry::Field { label, value, command } => {
                    out.push(row(value, RowKind::Field { label: label.clone(), command: command.clone() }))
                }
                Entry::Progress { label, figure, permille, note, moving } => out.push(row(
                    label,
                    RowKind::Progress { figure: figure.clone(), permille: (*permille).min(1000), note: note.clone(), moving: *moving },
                )),
                Entry::Stage { label, phase, note } => out.push(row(label, RowKind::Stage { phase: *phase, note: note.clone() })),
                Entry::Note { label, icon } => out.push(row(label, RowKind::Note { icon: *icon })),
                Entry::Sub { label, items, icon } => {
                    let path = if prefix.is_empty() { label.clone() } else { format!("{prefix}/{label}") };
                    let is_open = open.contains(&path);
                    out.push(row(label, RowKind::Sub { open: is_open, path: path.clone(), icon: *icon }));
                    if is_open {
                        walk(items, &path, depth + 1, open, out);
                    }
                }
            }
        }
    }
    let mut rows = Vec::new();
    walk(entries, "", 0, open, &mut rows);
    let mut top = m.pad + m.head_h;
    for r in &mut rows {
        r.height = match r.kind {
            RowKind::Separator => m.sep_h,
            RowKind::Slider { .. } => m.row_h + m.slide_h,
            RowKind::Field { .. } => m.row_h + m.line2 - 4 * m.row_h / 30,
            RowKind::Progress { .. } => m.row_h + m.slide_h + m.line2,
            RowKind::Stage { .. } => m.row_h - 4 * m.row_h / 30,
            _ => m.row_h,
        };
        r.top = top;
        top += r.height;
    }
    rows
}

/// Width and height of the window; `measure` is the width of a text in pixels.
pub fn size<C, S>(rows: &[Row<C, S>], m: &Metrics, measure: &dyn Fn(&str) -> i32) -> (i32, i32) {
    // a row's widest line: the text, or the text and what stands at its right end, an indent apart
    let beside = |a: &str, b: &str| if b.is_empty() { measure(a) } else { measure(a) + m.indent + measure(b) };
    let widest = |r: &Row<C, S>| match &r.kind {
        // a long path does not stretch the menu: it is shortened in its middle when drawn
        RowKind::Field { label, .. } => measure(&r.label).min(m.min_w * 4 / 3).max(measure(label)),
        RowKind::Progress { figure, note, .. } => beside(&r.label, figure).max(measure(note)),
        RowKind::Stage { note, .. } => beside(&r.label, note),
        RowKind::Item { action: Some((words, _)), .. } => beside(&r.label, words),
        _ => measure(&r.label),
    };
    let text = rows.iter().map(|r| widest(r) + m.indent * r.depth as i32).max().unwrap_or(0);
    let width = (2 * m.pad + m.gutter + text + m.arrow).max(m.min_w);
    (width, 2 * m.pad + m.head_h + rows.iter().map(|r| r.height).sum::<i32>())
}

/// ---- the page of the settings window: each setting expanded in place, as in the settings of the Claude app ----

/// What stands at the right end of a setting of the page, as drawn: the control of its kind with what it shows.
#[derive(Debug, Clone, PartialEq)]
pub enum Drawn<C, S> {
    /// no control: a click on the row sends its own command, its action is a button with its words
    Plain { enabled: bool, command: Option<C>, action: Option<(String, C)> },
    /// `buttons`: the setting's buttons beside the switch, each with the part of the row it takes
    Switch { on: bool, command: Option<C>, buttons: Vec<Segment<C>> },
    Segments(Vec<Segment<C>>),
    /// the choice now; a click drops its list down under the row, by `path`
    /// `buttons`: the setting's buttons left of the list, each with the part of the row it takes
    Dropdown { now: String, path: String, open: bool, buttons: Vec<Segment<C>> },
    Slider { value: i32, min: i32, max: i32, step: i32, slide: S },
    /// the value of the field, shortened in its middle, and a pencil
    Field { value: String, command: C },
}

/// One of the segments of a few choices, with the part of the row it takes.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment<C> {
    pub label: String,
    pub on: bool,
    pub command: Option<C>,
    pub span: (i32, i32),
}

/// The sizes of the page at 100 % scale, besides the metrics of its rows: the room left and right of the rows, a
/// switch, the track of a slider and the room of its value, the widest a list or a value may be, the room around the
/// words of a button or a segment.
#[derive(Debug, Clone, Copy)]
pub struct Page {
    pub margin: i32,
    pub switch: (i32, i32),
    pub track: i32,
    pub figure: i32,
    pub widest: i32,
    pub inner: i32,
}

pub const PAGE: Page = Page { margin: 24, switch: (40, 20), track: 180, figure: 56, widest: 260, inner: 14 };

impl Page {
    fn scaled(&self, k: f32) -> Page {
        let f = |v: i32| (v as f32 * k).round() as i32;
        Page { margin: f(self.margin), switch: (f(self.switch.0), f(self.switch.1)), track: f(self.track), figure: f(self.figure), widest: f(self.widest), inner: f(self.inner) }
    }
}

/// What of the page is open: `open` the folded groups opened by a click, `dropped` the one list dropped down, and
/// `collapse_after` the most rows a group shows before it folds (config.json settings_window.collapse_after).
pub struct Fold<'a> {
    pub open: &'a HashSet<String>,
    pub dropped: Option<&'a str>,
    pub collapse_after: usize,
}

/// What a click on a row of the page does: send a command, open or close a folded group, drop a list down or up.
#[derive(Debug, Clone, PartialEq)]
pub enum Click<C> {
    Nothing,
    Send(C),
    Fold(String),
    Drop(String),
}

/// The rows of the page of the settings window `width` wide: a setting is its name, its grey line and its control; a
/// group of the menu is a header with its rows expanded below it, folded only past `fold.collapse_after`; a dropped
/// list shows its choices under its row. `measure` is the width of a text, `wrap` the height of a text wrapped at a
/// width.
#[allow(clippy::too_many_arguments)]
pub fn page<C: Act, S: Slide<Act = C>>(
    entries: &[Entry<C, S>],
    fold: &Fold,
    width: i32,
    m: &Metrics,
    pg: &Page,
    measure: &dyn Fn(&str) -> i32,
    wrap: &dyn Fn(&str, i32) -> i32,
) -> Vec<Row<C, S>> {
    let lay = Lay { fold, width, m, pg, measure, wrap };
    let mut rows = Vec::new();
    lay.walk(entries, "", 0, 0, fold.collapse_after, &mut rows);
    let mut top = m.pad + m.head_h;
    for r in &mut rows {
        r.top = top;
        top += r.height;
    }
    rows
}

struct Lay<'a> {
    fold: &'a Fold<'a>,
    width: i32,
    m: &'a Metrics,
    pg: &'a Page,
    measure: &'a dyn Fn(&str) -> i32,
    wrap: &'a dyn Fn(&str, i32) -> i32,
}

fn path_of(prefix: &str, label: &str) -> String {
    if prefix.is_empty() { label.to_string() } else { format!("{prefix}/{label}") }
}

/// The name of the choice that is on in a list, looked for in its groups too.
fn chosen<C, S>(items: &[Entry<C, S>]) -> Option<String> {
    items.iter().find_map(|i| match i {
        Entry::Item { label, checked: Some(true), .. } => Some(label.clone()),
        Entry::Sub { items, .. } => chosen(items),
        _ => None,
    })
}

impl Lay<'_> {
    fn right(&self) -> i32 {
        self.width - self.pg.margin
    }

    /// The button of an action at the right end: as wide as its words, or a square for a sign alone; none without one.
    fn button(&self, words: Option<&str>) -> (i32, i32) {
        let right = self.right();
        match words {
            None => (right, right),
            Some("") => (right - self.m.row_h, right),
            Some(w) => (right - (self.measure)(w) - 2 * self.pg.inner, right),
        }
    }

    /// The widest name among the choices of a list, in its groups too.
    fn widest<C, S>(&self, items: &[Entry<C, S>]) -> i32 {
        items
            .iter()
            .map(|i| match i {
                Entry::Item { label, .. } => (self.measure)(label),
                Entry::Sub { items, .. } => self.widest(items),
                _ => 0,
            })
            .max()
            .unwrap_or(0)
    }

    /// `level`: how many headers are above; the rows of a header at the top stand at its own depth, those of a group in
    /// a group step in.
    fn walk<C: Act, S: Slide<Act = C>>(&self, entries: &[Entry<C, S>], prefix: &str, depth: usize, level: usize, collapse_after: usize, out: &mut Vec<Row<C, S>>) {
        let (m, right) = (self.m, self.right());
        for e in entries {
            let row = |label: &str, kind, height, aside| Row { label: label.into(), depth, kind, top: 0, height, aside };
            match e {
                // the thin lines between the rows of the page are its separators
                Entry::Separator => {}
                Entry::Setting { key, about, control, row: inner, buttons } => {
                    self.setting(about, *control, inner, buttons, prefix, depth, level, collapse_after, out);
                    if key.ends_with(".fresh") {
                        if let Some(RowKind::Setting { tint, .. }) = out.last_mut().map(|r| &mut r.kind) {
                            *tint = true;
                        }
                    }
                }
                Entry::Slider { .. } | Entry::Field { .. } => self.setting("", None, e, &[], prefix, depth, level, collapse_after, out),
                Entry::Sub { label, items, .. } => {
                    let path = path_of(prefix, label);
                    // a tool under its name folds always: its card shows when it is opened
                    let folds = items.iter().filter(|i| !matches!(i, Entry::Separator)).count() > collapse_after || matches!(items.as_slice(), [Entry::Command(_)]);
                    let open = folds.then(|| self.fold.open.contains(&path));
                    let aside = if folds { (right - m.arrow, right) } else { (right, right) };
                    out.push(row(label, RowKind::Header { path: path.clone(), open }, m.row_h + 2 * m.pad, aside));
                    if open != Some(false) {
                        let inner = if level == 0 { depth } else { depth + 1 };
                        self.walk(items, &path, inner, level + 1, collapse_after, out);
                    }
                }
                Entry::Item { label, checked, enabled, command, action } => {
                    let kind = RowKind::Item { checked: *checked, enabled: *enabled, command: command.clone(), action: action.clone() };
                    out.push(row(label, kind, m.row_h + m.pad, self.button(action.as_ref().map(|(w, _)| w.as_str()))));
                }
                Entry::Text { label, icon } | Entry::Doing { label, icon, .. } | Entry::Fold { label, icon, .. } => {
                    // a phrase of the chat wraps right of its sign
                    let left = self.pg.margin + m.indent * depth as i32 + if icon.is_some() { m.gutter } else { 0 };
                    let doing = matches!(e, Entry::Doing { .. });
                    out.push(row(label, RowKind::Text { icon: *icon, doing, fold: None }, (self.wrap)(label, right - left) + 2 * m.pad, (right, right)));
                }
                Entry::Message { person, chips, pieces } => self.message(*person, chips, pieces, prefix, depth, out),
                Entry::Command(card) => {
                    let left = self.pg.margin + m.indent * depth as i32;
                    let height = 2 * m.pad + m.row_h + m.line2 + m.row_h + m.line2 + card.args.len() as i32 * m.line2 + 2 * m.pad;
                    out.push(row(&card.name, RowKind::Command(card.clone()), height + m.pad, (left, right)));
                }
                // what a settings page does not hold is laid out as a menu lays it out
                other => out.extend(flatten(std::slice::from_ref(other), &HashSet::new(), m).into_iter().map(|r| Row { depth, aside: (right, right), ..r })),
            }
        }
    }

    /// A message of a chat: its chips in a row (a chip opened shows its whole text under them), then the person's words
    /// as a bubble at the right as wide as they need, or a reply's words and cards in their order.
    fn message<C: Act, S: Slide<Act = C>>(&self, person: bool, chips: &[Chip], pieces: &[Piece<C>], prefix: &str, depth: usize, out: &mut Vec<Row<C, S>>) {
        let (m, pg, right) = (self.m, self.pg, self.right());
        let left = pg.margin + m.indent * depth as i32;
        let row = |label: &str, kind, height, aside| Row { label: label.into(), depth, kind, top: 0, height, aside };
        let words: String = pieces.iter().map(|p| match p { Piece::Text(t) => t.as_str(), Piece::Card(c) => c.label.as_str() }).collect();
        if !chips.is_empty() {
            let mut laid: Vec<ChipRow> = chips
                .iter()
                .map(|c| {
                    let path = c.full.as_ref().map(|full| path_of(prefix, &format!("chip:{:x}:{}", fold_key(&words, full), c.label)));
                    let open = path.as_ref().is_some_and(|p| self.fold.open.contains(p));
                    // the words of a chip are small: four fifths of the font of the rows
                    let width = m.line2 + (self.measure)(&c.label) * 4 / 5 + 2 * pg.inner + if path.is_some() { m.arrow / 2 } else { 0 };
                    ChipRow { icon: c.icon, label: c.label.clone(), span: (0, width), path, open }
                })
                .collect();
            let opened: Vec<(String, Chip)> = laid.iter().zip(chips).filter(|(l, _)| l.open).filter_map(|(l, c)| Some((l.path.clone()?, c.clone()))).collect();
            // the chips of the person stand at the right, over its bubble; those of a reply follow its sign. What does
            // not fit goes on the next line, and a chip wider than a whole line is cut to it (a narrow window)
            let start = if person { left } else { left + m.gutter };
            let room = (right - start).max(1);
            let mut lines: Vec<Vec<ChipRow>> = Vec::new();
            let mut used = 0;
            for mut c in laid {
                c.span.1 = c.span.1.min(room);
                match lines.last_mut() {
                    Some(line) if used + m.pad + c.span.1 <= room => {
                        used += m.pad + c.span.1;
                        line.push(c);
                    }
                    _ => {
                        used = c.span.1;
                        lines.push(vec![c]);
                    }
                }
            }
            for mut line in lines {
                let total: i32 = line.iter().map(|c| c.span.1).sum::<i32>() + m.pad * (line.len() as i32 - 1);
                let mut x = if person { right - total } else { start };
                for c in line.iter_mut() {
                    c.span = (x, x + c.span.1);
                    x = c.span.1 + m.pad;
                }
                out.push(row("", RowKind::Chips { chips: line }, m.line2 + 2 * m.pad, (right, right)));
            }
            for (path, c) in opened {
                if c.lines.is_empty() && c.cards.is_empty() {
                    if let Some(full) = &c.full {
                        out.push(row(full, RowKind::Text { icon: None, doing: false, fold: None }, (self.wrap)(full, right - left) + 2 * m.pad, (right, right)));
                    }
                    continue;
                }
                // a clean list: the first lines, «ещё N» for the rest until it is clicked, then the cards
                let more = format!("{path}/more");
                let all = c.first == 0 || self.fold.open.contains(&more);
                let shown = if all { c.lines.len() } else { c.lines.len().min(c.first) };
                for (words, note) in &c.lines[..shown] {
                    out.push(row(words, RowKind::Line { note: note.clone() }, m.row_h, (left, right)));
                }
                if shown < c.lines.len() {
                    out.push(row(&c.more, RowKind::More { path: more }, m.row_h, (left, right)));
                }
                for card in &c.cards {
                    self.walk(&[Entry::<C, S>::Command(card.clone())], prefix, depth, 0, usize::MAX, out);
                }
            }
        }
        if person {
            let most = (right - left) * 4 / 5 - 2 * pg.inner;
            let inner = (self.measure)(&words).min(most).max(m.row_h);
            let height = (self.wrap)(&words, inner) + 2 * m.pad;
            out.push(row(&words, RowKind::Bubble, height + 2 * m.pad, (right - inner - 2 * pg.inner, right)));
            return;
        }
        let text_left = left + m.gutter;
        for (i, piece) in pieces.iter().enumerate() {
            match piece {
                Piece::Text(t) => out.push(row(t, RowKind::Reply { lead: i == 0 }, (self.wrap)(t, right - text_left) + 2 * m.pad, (right, right))),
                Piece::Card(c) => {
                    let folds = c.command.is_none() && (c.detail.is_some() || !c.cards.is_empty());
                    let path = folds.then(|| path_of(prefix, &format!("card:{i}:{:x}:{}", fold_key(&words, c.detail.as_deref().unwrap_or_default()), c.label)));
                    let open = path.as_ref().is_some_and(|p| self.fold.open.contains(p));
                    let kind = RowKind::Card { icon: c.icon, group: c.group, result: c.result.clone(), pending: c.pending, command: c.command.clone(), fold: path.map(|p| (p, open)) };
                    out.push(row(&c.label, kind, m.row_h + m.pad, (text_left, right)));
                    if open {
                        if let Some(detail) = &c.detail {
                            out.push(row(detail, RowKind::Text { icon: None, doing: false, fold: None }, (self.wrap)(detail, right - text_left) + 2 * m.pad, (right, right)));
                        }
                        for card in &c.cards {
                            self.walk(&[Entry::<C, S>::Command(card.clone())], prefix, depth, 0, usize::MAX, out);
                        }
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn setting<C: Act, S: Slide<Act = C>>(&self, about: &str, control: Option<Control>, inner: &Entry<C, S>, buttons: &[(String, C)], prefix: &str, depth: usize, level: usize, collapse_after: usize, out: &mut Vec<Row<C, S>>) {
        let (m, pg, right) = (self.m, self.pg, self.right());
        let height = if about.is_empty() { m.row_h + m.pad } else { m.row_h + m.line2 + m.pad };
        let row = |label: &str, control: Drawn<C, S>, aside: (i32, i32)| Row {
            label: label.into(),
            depth,
            kind: RowKind::Setting { about: about.into(), control, tint: false },
            top: 0,
            height,
            aside,
        };
        match inner {
            Entry::Item { label, checked, command, .. } if control == Some(Control::Switch) => {
                // the buttons from the switch leftwards, `inner` apart from it
                let mut x = right - pg.switch.0 - if buttons.is_empty() { 0 } else { pg.inner };
                let mut beside: Vec<Segment<C>> = buttons.iter().rev().map(|(words, c)| {
                    let span = (x - (self.measure)(words) - 2 * pg.inner, x);
                    x = span.0;
                    Segment { label: words.clone(), on: false, command: Some(c.clone()), span }
                }).collect();
                beside.reverse();
                let left = beside.first().map_or(right - pg.switch.0, |b| b.span.0);
                out.push(row(label, Drawn::Switch { on: *checked == Some(true), command: command.clone(), buttons: beside }, (left, right)))
            }
            Entry::Item { label, enabled, command, action, .. } => {
                let aside = self.button(action.as_ref().map(|(w, _)| w.as_str()));
                out.push(row(label, Drawn::Plain { enabled: *enabled, command: command.clone(), action: action.clone() }, aside))
            }
            Entry::Sub { label, items, .. } if control == Some(Control::Segments) => {
                let choices: Vec<_> = items.iter().filter_map(|i| match i {
                    Entry::Item { label, checked, command, .. } => Some((label, *checked == Some(true), command)),
                    _ => None,
                }).collect();
                let total: i32 = choices.iter().map(|(l, _, _)| (self.measure)(l) + 2 * pg.inner).sum();
                let mut x = right - total;
                let parts = choices
                    .into_iter()
                    .map(|(label, on, command)| {
                        let span = (x, x + (self.measure)(label) + 2 * pg.inner);
                        x = span.1;
                        Segment { label: label.clone(), on, command: command.clone(), span }
                    })
                    .collect();
                out.push(row(label, Drawn::Segments(parts), (right - total, right)));
            }
            Entry::Sub { label, items, .. } => {
                let path = path_of(prefix, label);
                let open = self.fold.dropped == Some(path.as_str());
                let w = self.widest(items).min(pg.widest) + 2 * pg.inner + m.arrow;
                // the buttons from the list leftwards, `inner` apart from it: a button with no words is a square sign
                let mut x = right - w - if buttons.is_empty() { 0 } else { pg.inner };
                let mut beside: Vec<Segment<C>> = buttons.iter().rev().map(|(words, c)| {
                    let width = if words.is_empty() { m.row_h } else { (self.measure)(words) + 2 * pg.inner };
                    let span = (x - width, x);
                    x = span.0;
                    Segment { label: words.clone(), on: false, command: Some(c.clone()), span }
                }).collect();
                beside.reverse();
                let left = beside.first().map_or(right - w, |b| b.span.0);
                out.push(row(label, Drawn::Dropdown { now: chosen(items).unwrap_or_default(), path: path.clone(), open, buttons: beside }, (left, right)));
                if open {
                    // the list that was asked for is shown whole: none of its groups folds
                    self.walk(items, &path, depth + 1, level + 1, usize::MAX, out);
                }
            }
            Entry::Slider { label, value, min, max, step, slide } => out.push(row(
                label,
                Drawn::Slider { value: *value, min: *min, max: *max, step: *step, slide: *slide },
                (right - pg.figure - pg.track, right - pg.figure),
            )),
            Entry::Field { label, value, command } => {
                let w = (self.measure)(value).min(pg.widest) + m.arrow;
                out.push(row(label, Drawn::Field { value: value.clone(), command: command.clone() }, (right - w, right)))
            }
            other => self.walk(std::slice::from_ref(other), prefix, depth, level, collapse_after, out),
        }
    }
}

/// The tabs of the bar at the top of the page, side by side from `left`: each as wide as its name and `inner` on both
/// sides.
pub fn tab_spans(labels: &[&str], left: i32, inner: i32, measure: &dyn Fn(&str) -> i32) -> Vec<(i32, i32)> {
    let mut x = left;
    labels
        .iter()
        .map(|l| {
            let span = (x, x + measure(l) + 2 * inner);
            x = span.1;
            span
        })
        .collect()
}

/// The key of a chip's fold: its message and its text, so a chip opened stays open while its chat is read again.
fn fold_key(words: &str, full: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (words, full).hash(&mut h);
    h.finish()
}

/// The chat composer: attachment picker, edit and send arrow above the attachment status and the chat's buttons.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BandLayout {
    /// under the field right left of the model: the button of the app of the chat, when it has one
    pub handoff: Option<(i32, i32)>,
    pub attach: (i32, i32),
    pub field: (i32, i32),
    pub send: (i32, i32),
    pub detail: (i32, i32),
    pub buttons: Vec<(i32, i32)>,
}

pub fn band_layout(left: i32, right: i32, send: i32, widths: &[i32], gap: i32, handoff: i32) -> BandLayout {
    let mut x = right;
    let mut buttons: Vec<(i32, i32)> = widths.iter().rev().map(|w| {
        let span = (x - w, x);
        x = span.0 - gap;
        span
    }).collect();
    buttons.reverse();
    let handoff = (handoff > 0).then(|| {
        let span = (x - handoff, x);
        x = span.0 - gap;
        span
    });
    BandLayout {
        handoff,
        attach: (left, left + send),
        field: (left + send, right - send),
        send: (right - send, right),
        detail: (left, x),
        buttons,
    }
}

/// What of the band is under a point: the send arrow on the first line, a button of the second line by its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BandPart {
    Handoff,
    Attach,
    RemoveAttachment,
    Send,
    Button(usize),
}

pub fn band_at(x: i32, second_line: bool, band: &BandLayout) -> Option<BandPart> {
    if second_line {
        if band.handoff.is_some_and(|(l, r)| (l..r).contains(&x)) {
            return Some(BandPart::Handoff);
        }
        return band.buttons.iter().position(|&(l, r)| (l..r).contains(&x)).map(BandPart::Button);
    }
    if (band.attach.0..band.attach.1).contains(&x) {
        return Some(BandPart::Attach);
    }
    (band.send.0..band.send.1).contains(&x).then_some(BandPart::Send)
}

/// The buttons of the bar at the bottom of the column from `left`, `gap` apart: each a square `unit` wide, and right
/// beside a button with more (`more`) its chevron `chevron` wide.
pub fn bar_spans(left: i32, unit: i32, chevron: i32, gap: i32, more: &[bool]) -> Vec<((i32, i32), Option<(i32, i32)>)> {
    let mut x = left;
    more.iter().map(|&has| {
        let main = (x, x + unit);
        let side = has.then_some((main.1, main.1 + chevron));
        x = side.map_or(main.1, |s| s.1) + gap;
        (main, side)
    }).collect()
}

/// The button of the bar under `x`: its place, and whether it is its chevron.
pub fn bar_at(x: i32, spans: &[((i32, i32), Option<(i32, i32)>)]) -> Option<(usize, bool)> {
    spans.iter().enumerate().find_map(|(i, (main, side))| {
        if (main.0..main.1).contains(&x) {
            Some((i, false))
        } else {
            side.filter(|s| (s.0..s.1).contains(&x)).map(|_| (i, true))
        }
    })
}

/// Where a point falls in a row of the column of chats: its microphone at the left, its «⋯» at the right, the rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowPart {
    Mic,
    Menu,
    Row,
}

pub fn row_part(x: i32, width: i32, m: &Metrics) -> RowPart {
    if x < m.pad * 2 + m.gutter {
        RowPart::Mic
    } else if x >= width - m.pad * 2 - m.arrow {
        RowPart::Menu
    } else {
        RowPart::Row
    }
}

/// The row «Новый чат» under the name of the window, as in Codex: its top and bottom in the column.
pub fn new_chat_span(m: &Metrics) -> (i32, i32) {
    (m.pad + m.head_h, m.pad + m.head_h + m.row_h - m.pad)
}

/// Where the sections of the column start: under the name, and under the row «Новый чат» when there is one.
pub fn column_top(m: &Metrics, new_chat: bool) -> i32 {
    m.pad * 2 + m.head_h + if new_chat { m.row_h - m.pad } else { 0 }
}

/// The tab under `x`.
pub fn tab_at(x: i32, spans: &[(i32, i32)]) -> Option<usize> {
    spans.iter().position(|&(l, r)| (l..r).contains(&x))
}

/// What Enter in the text field sends: the line typed, trimmed; nothing for an empty one.
pub fn typed_line(text: &str) -> Option<String> {
    Some(text.trim().to_string()).filter(|t| !t.is_empty())
}

pub const CLEAR_SCREEN_COMMAND: &str = "/cls";

fn slash_completion(text: &str) -> Option<&'static str> {
    (text.starts_with('/') && text != CLEAR_SCREEN_COMMAND && CLEAR_SCREEN_COMMAND.starts_with(text))
        .then_some(CLEAR_SCREEN_COMMAND)
}

#[test]
fn slash_lists_cls_and_accepts_its_prefixes() {
    for prefix in ["/", "/c", "/cl"] {
        assert_eq!(slash_completion(prefix), Some("/cls"));
    }
    for text in ["", "/cls", "/clear", "/clean", "message /c", "/cl other"] {
        assert_eq!(slash_completion(text), None);
    }
}

/// The band the text field takes at the bottom of the page, two lines (the field, the buttons under it): none on a tab
/// without one.
pub fn input_band(input: bool, m: &Metrics) -> i32 {
    if input { 2 * m.row_h + 4 * m.pad } else { 0 }
}

/// What a click at `x` on a row of the page does: an action's button sends the action, the rest of the row its own
/// command; a switch flips anywhere on its row; a segment picks itself; a list drops down; a folded header opens.
pub fn click<C: Act, S: Slide<Act = C>>(row: &Row<C, S>, x: i32) -> Click<C> {
    let on_button = (row.aside.0..row.aside.1).contains(&x);
    let send = |c: &Option<C>| c.clone().map_or(Click::Nothing, Click::Send);
    let plain = |enabled: bool, command: &Option<C>, action: &Option<(String, C)>| match action {
        Some((_, c)) if on_button => Click::Send(c.clone()),
        _ if enabled => send(command),
        _ => Click::Nothing,
    };
    match &row.kind {
        RowKind::Header { open: Some(_), path } => Click::Fold(path.clone()),
        RowKind::Item { enabled, command, action, .. } => plain(*enabled, command, action),
        RowKind::Setting { control, .. } => match control {
            Drawn::Plain { enabled, command, action } => plain(*enabled, command, action),
            Drawn::Switch { command, buttons, .. } => match buttons.iter().find(|b| (b.span.0..b.span.1).contains(&x)) {
                Some(b) => send(&b.command),
                None => send(command),
            },
            Drawn::Segments(parts) => parts.iter().find(|p| (p.span.0..p.span.1).contains(&x)).map_or(Click::Nothing, |p| send(&p.command)),
            Drawn::Dropdown { path, buttons, .. } => match buttons.iter().find(|b| (b.span.0..b.span.1).contains(&x)) {
                Some(b) => send(&b.command),
                None => Click::Drop(path.clone()),
            },
            Drawn::Field { command, .. } => Click::Send(command.clone()),
            Drawn::Slider { .. } => Click::Nothing,
        },
        RowKind::Chips { chips } => chips.iter().find(|c| (c.span.0..c.span.1).contains(&x)).and_then(|c| c.path.clone()).map_or(Click::Nothing, Click::Fold),
        RowKind::Card { command: None, fold: Some((path, _)), .. } => Click::Fold(path.clone()),
        RowKind::Card { command, .. } => send(command),
        RowKind::More { path } => Click::Fold(path.clone()),
        _ => Click::Nothing,
    }
}

/// Whether the highlight under the pointer lights a row of the page: where the whole row acts. Segments and a
/// slider act by their own part only, and a header that does not fold is not a button.
pub fn lights<C, S>(kind: &RowKind<C, S>) -> bool {
    match kind {
        RowKind::Item { enabled, command, .. } => *enabled && command.is_some(),
        RowKind::Header { open, .. } => open.is_some(),
        RowKind::Setting { control, .. } => match control {
            Drawn::Plain { enabled, command, .. } => *enabled && command.is_some(),
            Drawn::Switch { command, .. } => command.is_some(),
            Drawn::Dropdown { .. } | Drawn::Field { .. } => true,
            Drawn::Segments(_) | Drawn::Slider { .. } => false,
        },
        RowKind::Card { command, fold, .. } => command.is_some() || fold.is_some(),
        RowKind::More { .. } => true,
        _ => false,
    }
}

// The group a popup asked by the program opens with unfolded (its name's start, such as the models when Daimo has
/// none to think with): taken by the next popup.
static UNFOLD: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// How long the next popup stays before it closes by itself (a short note); None: until it is left.
static CLOSE_AFTER: std::sync::Mutex<Option<std::time::Duration>> = std::sync::Mutex::new(None);

/// The next popup closes by itself after `d`.
pub fn close_after(d: std::time::Duration) {
    *CLOSE_AFTER.lock().unwrap() = Some(d);
}

/// The next menu opens the matching group and its parent groups.
pub fn unfold_next(start: &str) {
    *UNFOLD.lock().unwrap() = Some(start.to_string());
}

/// The paths from the menu root to the first group whose name starts with the requested prefix.
pub fn unfolded<C: Act, S: Slide<Act = C>>(entries: &[Entry<C, S>], start: Option<&str>) -> HashSet<String> {
    let Some(start) = start else { return HashSet::new() };
    fn path<C, S>(entries: &[Entry<C, S>], parent: &str, start: &str, open: &mut HashSet<String>) -> bool {
        for entry in entries {
            match entry {
                Entry::Sub { label, items, .. } => {
                    let name = if parent.is_empty() { label.clone() } else { format!("{parent}/{label}") };
                    if label.starts_with(start) || path(items, &name, start, open) {
                        open.insert(name);
                        return true;
                    }
                }
                Entry::Setting { row, .. } if path(std::slice::from_ref(row.as_ref()), parent, start, open) => return true,
                _ => {}
            }
        }
        false
    }
    let mut open = HashSet::new();
    path(entries, "", start, &mut open);
    open
}

/// The row under height `y` of the window: none on what does nothing (a separator, a bar, a stage).
pub fn hit<C, S>(rows: &[Row<C, S>], _m: &Metrics, y: i32) -> Option<usize> {
    rows.iter().position(|r| {
        !matches!(r.kind, RowKind::Separator | RowKind::Progress { .. } | RowKind::Stage { .. } | RowKind::Note { .. } | RowKind::Text { fold: None, .. } | RowKind::HintFooter { .. } | RowKind::Header { open: None, .. }) && (r.top..r.top + r.height).contains(&y)
    })
}

/// The left and right ends of a slider's track in a window `w` wide: under its name, up to the arrow column.
pub fn track<C, S>(row: &Row<C, S>, w: i32, m: &Metrics) -> (i32, i32) {
    (m.pad + m.gutter + m.indent * row.depth as i32, w - m.pad - m.arrow)
}

/// The value at `x` on a track `span`: the nearest whole step from `min`, never outside `min..=max`.
pub fn value_at(x: i32, span: (i32, i32), min: i32, max: i32, step: i32) -> i32 {
    let t = ((x - span.0) as f32 / (span.1 - span.0).max(1) as f32).clamp(0.0, 1.0);
    let step = step.max(1);
    let steps = (t * (max - min) as f32 / step as f32).round() as i32;
    (min + steps * step).min(max)
}

/// Where on the track `span` the knob of `value` sits.
pub fn x_at(value: i32, span: (i32, i32), min: i32, max: i32) -> i32 {
    let t = (value - min) as f32 / (max - min).max(1) as f32;
    span.0 + (t.clamp(0.0, 1.0) * (span.1 - span.0) as f32).round() as i32
}

/// A value dragged on a slider, kept in the entries so that a submenu opened later shows it.
pub fn set_slider<C: Act, S: Slide<Act = C>>(entries: &mut [Entry<C, S>], which: S, to: i32) {
    for e in entries {
        match e {
            Entry::Slider { value, slide, .. } if *slide == which => *value = to,
            Entry::Sub { items, .. } => set_slider(items, which, to),
            Entry::Setting { row, .. } => set_slider(std::slice::from_mut(row.as_mut()), which, to),
            _ => {}
        }
    }
}

/// The point the windows open from: the lower right corner of the work area, where the clock is.
pub fn corner(work: (i32, i32, i32, i32)) -> (i32, i32) {
    (work.2, work.3)
}

/// What opened a popup. One rule for all of them (author, 2026-11-29): a popup opened by a click in a window of Daimo
/// (the «+», the «⋯» of a chat, a chevron of the bar, the button of the model) stands beside that click; one opened
/// from the icon by the clock, or by Daimo itself, stands by the clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opener {
    Clock,
    Pointer,
}

/// The point a popup stands at (`place` puts its corner there): the click that opened it, or the corner by the clock.
pub fn anchor(opener: Opener, pointer: (i32, i32), work: (i32, i32, i32, i32)) -> (i32, i32) {
    match opener {
        Opener::Clock => corner(work),
        Opener::Pointer => pointer,
    }
}

thread_local! {
    static NEXT_OPENER: std::cell::Cell<Opener> = const { std::cell::Cell::new(Opener::Clock) };
}

/// The next popup of this thread was opened by a click in a window: it stands beside the pointer. The one after it
/// stands by the clock again.
pub fn beside_pointer() {
    NEXT_OPENER.with(|o| o.set(Opener::Pointer));
}

/// Where the window goes: its right edge at the cursor, above it when there is no room below, inside `work`
/// (left, top, right, bottom).
pub fn place(cursor: (i32, i32), size: (i32, i32), work: (i32, i32, i32, i32)) -> (i32, i32) {
    let (left, top, right, bottom) = work;
    let x = (cursor.0 - size.0).clamp(left, (right - size.0).max(left));
    let y = if cursor.1 + size.1 > bottom { cursor.1 - size.1 } else { cursor.1 };
    (x, y.clamp(top, (bottom - size.1).max(top)))
}

/// The window's height for a content `full` tall: at most `share` of the work area's height, the rest scrolls.
pub fn view_height(full: i32, work_h: i32, share: f32) -> i32 {
    full.min((work_h as f32 * share).round() as i32)
}

/// The scroll kept between none and the last row at the bottom of the window.
pub fn clamp_scroll(scroll: i32, full: i32, view: i32) -> i32 {
    scroll.clamp(0, (full - view).max(0))
}

/// The height in the content of a point at `y` in the window: the header stays, what is below it is scrolled.
pub fn content_y(y: i32, scroll: i32, head_bottom: i32) -> i32 {
    if y < head_bottom { y } else { y + scroll }
}

/// Whether the highlight moved since the frame drawn last far enough to be seen: a window is drawn again only on a
/// change, not at every tick of its timer.
pub fn frame_changed(painted: &Glide, now: &Glide) -> bool {
    (painted.top - now.top).abs() > 0.5 || (painted.height - now.height).abs() > 0.5 || (painted.shown - now.shown).abs() > 0.004
}

/// Whether a row from `top`, `height` tall, has a part between `from` and `to` of the page: only those are painted.
pub fn shows(top: i32, height: i32, from: i32, to: i32) -> bool {
    top + height > from && top < to
}

/// The thumb of the scrollbar of a page under a header down to `head`, seen down to `bottom` of the window, `full`
/// tall, scrolled by `scroll`: its top and length (at least `min_len`), None when the page fits.
pub fn thumb(head: i32, bottom: i32, full: i32, scroll: i32, min_len: i32) -> Option<(i32, i32)> {
    if full <= bottom || bottom <= head {
        return None;
    }
    let (view, rest) = (bottom - head, (full - head).max(1));
    let len = ((i64::from(view) * i64::from(view) / i64::from(rest)) as i32).max(min_len).min(view);
    let offset = i64::from(view - len) * i64::from(clamp_scroll(scroll, full, bottom)) / i64::from(full - bottom);
    Some((head + offset as i32, len))
}

#[cfg(test)]
#[test]
fn an_empty_scroll_view_has_no_thumb() {
    assert_eq!(thumb(30, 30, 500, 0, 20), None);
}

/// The scroll of the page when the thumb, `len` long, is held with its top at `top`: the same share of the page.
pub fn thumb_scroll(top: i32, head: i32, bottom: i32, full: i32, len: i32) -> i32 {
    let max = (full - bottom).max(0);
    let room = (bottom - head - len).max(1) as i64;
    ((i64::from(top - head) * i64::from(max) / room) as i32).clamp(0, max)
}

/// A click at `y` on the track of the scrollbar: above the thumb a page up, below it a page down, on it nothing.
pub fn track_page(y: i32, (at, len): (i32, i32), scroll: i32, page: i32, max: i32) -> i32 {
    if y < at {
        (scroll - page).max(0)
    } else if y >= at + len {
        (scroll + page).min(max)
    } else {
        scroll
    }
}

/// Whether a window of this kind draws its own frame: the main window has no title bar of Windows, as Codex (its
/// buttons in the corner of its top, its empty top moves it); the settings window the same, so both look alike.
pub fn own_frame(kind: u8) -> bool {
    kind == MAIN_KIND || kind == SETTINGS_KIND
}

/// The three buttons of a window of its own frame at the right end of its top: minimise, maximise, close.
pub fn caption_spans(width: i32, button: i32) -> [(i32, i32); 3] {
    std::array::from_fn(|i| {
        let left = width - (3 - i as i32) * button;
        (left, left + button)
    })
}

/// The button of the frame under a point, `height` the height of the buttons.
pub fn caption_at(x: i32, y: i32, width: i32, button: i32, height: i32) -> Option<usize> {
    (0..height).contains(&y).then(|| caption_spans(width, button).iter().position(|&(l, r)| (l..r).contains(&x))).flatten()
}

/// What of a window of its own frame is at a point of its inside (WM_NCHITTEST): an edge or a corner `border` thick
/// resizes it, the empty top (`caption`) moves it, the rest is its inside. A maximised window has no edges.
pub fn frame_hit(x: i32, y: i32, (w, h): (i32, i32), border: i32, caption: bool, maximised: bool) -> u32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::{HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT};
    if !maximised {
        let (left, right, top, bottom) = (x < border, x >= w - border, y < border, y >= h - border);
        let edge = match (top, bottom, left, right) {
            (true, _, true, _) => Some(HTTOPLEFT),
            (true, _, _, true) => Some(HTTOPRIGHT),
            (_, true, true, _) => Some(HTBOTTOMLEFT),
            (_, true, _, true) => Some(HTBOTTOMRIGHT),
            (true, ..) => Some(HTTOP),
            (_, true, ..) => Some(HTBOTTOM),
            (_, _, true, _) => Some(HTLEFT),
            (_, _, _, true) => Some(HTRIGHT),
            _ => None,
        };
        if let Some(edge) = edge {
            return edge;
        }
    }
    if caption { HTCAPTION } else { HTCLIENT }
}

/// The frame of a window of its own: the main window resizes and maximises (a double click on its empty top too), the
/// settings window keeps its size.
pub fn style_of(kind: u8) -> u32 {
    if kind == MAIN_KIND { WS_OVERLAPPEDWINDOW } else { WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX }
}

/// The size of the inside from WM_SIZE.
pub fn client_of(lparam: LPARAM) -> (i32, i32) {
    ((lparam & 0xFFFF) as i32, ((lparam >> 16) & 0xFFFF) as i32)
}

/// The section of the settings window under height `y` of its left column: the sections start at `top`, each `row`
/// tall.
pub fn section_at(y: i32, top: i32, row: i32, count: usize) -> Option<usize> {
    (y >= top && row > 0).then(|| ((y - top) / row) as usize).filter(|&i| i < count)
}

/// The step of an item of the left column: one line, or two in a column of chats (the title, then the day, the provider
/// and the model in grey).
pub fn nav_step(m: &Metrics, two_lines: bool) -> i32 {
    m.row_h + m.pad + if two_lines { m.line2 } else { 0 }
}

/// The scroll of the left column kept between none and its last item at the bottom of `room`.
pub fn column_scroll(scroll: i32, count: usize, step: i32, top: i32, room: i32) -> i32 {
    scroll.clamp(0, (count as i32 * step + top - room).max(0))
}

/// The section the page shows after the sections came again: the one being switched to (`pending`, clicked) until
/// Daimo shows it, then the one Daimo shows, else the chosen one by its id. The second value: the wait for the
/// clicked one is over.
pub fn follow<C, S>(sections: &[Section<C, S>], chosen: &str, pending: Option<&str>) -> (usize, bool) {
    let by_id = |id: &str| sections.iter().position(|x| x.id == id);
    let shown = sections.iter().position(|x| x.chat.as_ref().is_some_and(|c| c.shown));
    match pending {
        Some(p) if shown.is_some_and(|i| sections[i].id == p) => (shown.unwrap_or(0), true),
        Some(p) => (by_id(p).or_else(|| by_id(chosen)).unwrap_or(0), false),
        None => (shown.or_else(|| by_id(chosen)).unwrap_or(0), false),
    }
}

/// The scroll of a chat's page after its lines came again: at its end it stays at the end; with older lines put above
/// (`prepended`) the lines in view stay where they were; else the view stays.
pub fn chat_scroll(scroll: i32, old_full: i32, new_full: i32, view: i32, prepended: bool) -> i32 {
    let (old_end, new_end) = ((old_full - view).max(0), (new_full - view).max(0));
    let at_end = scroll >= old_end;
    let to = if at_end { new_end } else if prepended { scroll + new_full - old_full } else { scroll };
    to.clamp(0, new_end)
}

/// How long the window takes to appear.
pub const FADE_MS: f32 = 140.0;

/// The opacity (0 to 255) `ms` after the window opened: fast at first and settling, like a door that is let go.
pub fn fade_alpha(ms: f32) -> u8 {
    let t = (ms / FADE_MS).clamp(0.0, 1.0);
    ((1.0 - (1.0 - t).powi(3)) * 255.0).round() as u8
}

/// The highlight under the pointer: it slides to the row that is hot instead of jumping, and fades when none is.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Glide {
    pub top: f32,
    pub height: f32,
    /// 0: invisible, 1: fully there
    pub shown: f32,
}

impl Glide {
    const TAU: f32 = 0.05;

    /// After `dt` seconds towards `target` (top and height of the hot row; none: fade out). Whether it still moves.
    pub fn step(&mut self, target: Option<(i32, i32)>, dt: f32) -> bool {
        let k = 1.0 - (-dt / Self::TAU).exp();
        match target {
            Some((top, height)) => {
                let (top, height) = (top as f32, height as f32);
                if self.shown < 0.02 {
                    // nothing was lit: it appears in place, it does not fly in from the last row
                    (self.top, self.height) = (top, height);
                } else {
                    self.top += (top - self.top) * k;
                    self.height += (height - self.height) * k;
                }
                self.shown += (1.0 - self.shown) * k;
                (self.top - top).abs() > 0.5 || (self.height - height).abs() > 0.5 || self.shown < 0.99
            }
            None => {
                self.shown += (0.0 - self.shown) * k;
                self.shown > 0.01
            }
        }
    }
}

/// The state of the tutor for the header: the words of the tray tooltip without its name, starting with a capital.
pub fn status_line(words: &str, lang: &str) -> String {
    let rest = words.strip_prefix(crate::locale::strings(lang).t("tray.prefix").as_str()).unwrap_or(words);
    let mut c = rest.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// Straight-alpha RGBA laid over the background: BGRA pixels, opaque, as GDI draws them.
pub fn composite(rgba: &[u8], bg: crate::theme::Rgb) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len());
    for p in rgba.chunks_exact(4) {
        let a = f32::from(p[3]) / 255.0;
        let over = |c: u8, b: u8| (f32::from(c) * a + f32::from(b) * (1.0 - a)).round() as u8;
        out.extend([over(p[2], bg.2), over(p[1], bg.1), over(p[0], bg.0), 255]);
    }
    out
}

// ---- the window: draws the rows with GDI, takes the mouse and the keys, closes when it loses the focus ----

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::{null, null_mut};

use tokio::sync::mpsc::UnboundedSender;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::{
    AlphaBlend, BeginPaint, BitBlt, CreateDIBSection, BLENDFUNCTION, AC_SRC_ALPHA, AC_SRC_OVER, DT_CALCRECT, DT_CENTER, DT_WORDBREAK, DT_BOTTOM, DT_END_ELLIPSIS, DT_NOPREFIX, DT_PATH_ELLIPSIS, DT_RIGHT, DT_TOP, Ellipse, DT_SINGLELINE, DT_VCENTER, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen, CreateSolidBrush, DeleteDC,
    DeleteObject, DrawTextW, EndPaint, FillRect, FrameRect, GetDC, GetMonitorInfoW, GetStockObject,
    GetTextExtentPoint32W, InvalidateRect, SetDIBitsToDevice, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, LineTo, MonitorFromPoint, MoveToEx, ReleaseDC, RestoreDC, RoundRect, SaveDC, SelectObject, SetWindowOrgEx, IntersectClipRect,
    SetBkColor, SetBkMode, SetTextColor, HDC, HFONT, MONITORINFO, MONITOR_DEFAULTTONEAREST, NULL_BRUSH, NULL_PEN, PAINTSTRUCT, PS_SOLID,
    SRCCOPY, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow, SetThreadDpiAwarenessContext};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus, VK_ESCAPE};
use windows_sys::Win32::UI::Shell::DragAcceptFiles;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, GetWindowRect, LoadCursorW, RegisterClassW, SetForegroundWindow,
    SetWindowPos, ShowWindow, CS_DROPSHADOW, IDC_ARROW, GetWindowLongPtrW, KillTimer, SetLayeredWindowAttributes, SetTimer,
    SetWindowLongPtrW, GWL_EXSTYLE, LWA_ALPHA, WM_TIMER, WS_EX_LAYERED,
    SWP_NOACTIVATE, SWP_NOZORDER, SW_SHOW, WA_INACTIVE, WM_ACTIVATE, WM_CAPTURECHANGED, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_MOUSEWHEEL,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    WS_CAPTION, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_OVERLAPPEDWINDOW, WS_SYSMENU, WM_SIZE,
    CallWindowProcW, GetWindowTextLengthW, GetWindowTextW, SendMessageW, SetWindowTextW, ES_AUTOHSCROLL, GWLP_WNDPROC, SW_HIDE,
    WM_CHAR, WM_CLEAR, WM_CTLCOLOREDIT, WM_CUT, WM_DROPFILES, WM_PASTE, WM_SETFONT, WM_SETTEXT, WNDPROC, WS_CHILD, IsIconic, SW_RESTORE,
    IDC_SIZEWE, SetCursor, WM_SETCURSOR,
};

use crate::attachment;
use crate::theme::Palette;

/// At 100 % scale.
pub const METRICS: Metrics = Metrics { pad: 6, row_h: 32, sep_h: 11, indent: 18, gutter: 34, arrow: 28, min_w: 290, head_h: 56, slide_h: 16, line2: 18 };
/// The ring of the header, at 100 % scale.
const ICON_PX: i32 = 40;
const TIMER: usize = 1;
const FONT_PX: i32 = 15;
/// A hint is compact: its words smaller than those of a menu, its rows lower, its sides closer
const HINT_FONT_PX: i32 = 13;
const HINT_ROW_PX: i32 = 26;
const HINT_PAD_PX: i32 = 7;
const HINT_MIN_W_PX: i32 = 360;
/// one wave of light over the three dots of an action going on, in seconds
const DOT_PERIOD_S: f32 = 1.2;
const SMALL_PX: i32 = 12;
/// The square of a sign at the right end of a row, at 100 % scale: the 24-unit box of Lucide, its lines about 13 px.
const SIGN_PX: i32 = 16;
const CLASS: &str = "TutorPopupMenu";

struct State<C: Act, S: Slide<Act = C>> {
    entries: Vec<Entry<C, S>>,
    rows: Vec<Row<C, S>>,
    open: HashSet<String>,
    hover: Option<usize>,
    footer_hover: Option<bool>,
    palette: Palette,
    metrics: Metrics,
    scale: f32,
    font: HFONT,
    /// the second lines: the name over a field, the note under a bar, the note of a stage
    small: HFONT,
    tx: UnboundedSender<C>,
    size: (i32, i32),
    cursor: (i32, i32),
    work: (i32, i32, i32, i32),
    /// the highlight under the pointer, sliding between rows
    glide: Glide,
    /// the ring of the header: what the tray icon shows, larger, and the state in words
    status: Box<dyn Fn() -> crate::tray::State>,
    ring: crate::tray::Animator,
    key: Option<crate::tray::Key>,
    icon: Vec<u8>,
    icon_px: i32,
    status_text: String,
    /// the language of the words in the header
    locale: String,
    /// the second line of the header
    subtitle: String,
    born: Instant,
    last: Instant,
    alpha: u8,
    /// still a layered window (while it fades in); afterwards a plain one, so that it keeps its shadow
    layered: bool,
    /// the slider row being dragged, held by the mouse capture until the button is let go
    drag: Option<usize>,
    /// the entries and the subtitle as the tutor has them now: read again every `refresh` while the menu is open, so
    /// that a choice made in it shows checked without closing it
    refresh: Option<Box<dyn Fn() -> (Vec<Entry<C, S>>, String)>>,
    every: std::time::Duration,
    refreshed: Instant,
    /// how far the rows are scrolled, and the share of the screen the window may take (config.json menu_max_height)
    scroll: i32,
    max_share: f32,
    /// the first line of the header in the program's own words; None: the state of the ring in words, as the tutor has it
    title: Option<Box<dyn Fn() -> String>>,
    /// a short note: when it opened and for how long, by its clock, which stands still under the pointer; it closes
    /// by itself when that time is up, and its countdown ring empties with it
    timed: Option<(Instant, std::time::Duration)>,
    clock: PopupClock,
    hint: Option<HintPlacement>,
    /// the settings window: its column of sections; the rows are those of the chosen section
    nav: Option<Nav<C, S>>,
    /// on the page of the settings window: the list dropped down (its path), and where the pointer is across the rows
    dropped: Option<String>,
    pointer: i32,
    /// the highlight as it was drawn last: a window is drawn again only when it moved since (frame_changed)
    painted: Glide,
    /// the rows or the frame changed since the last drawing
    dirty: bool,
    /// the thumb of the scrollbar held: where in it the pointer took it
    thumb_grab: Option<(ScrollPane, i32)>,
}

/// The column of sections of the settings window and what the window needs besides the rows of a menu.
struct Nav<C: Act, S: Slide<Act = C>> {
    sections: Vec<Section<C, S>>,
    chosen: usize,
    hover: Option<usize>,
    /// the width of the column, and the size of the window's inside
    width: i32,
    client: (i32, i32),
    /// the name of the window, at the top of the column
    title: String,
    title_font: HFONT,
    /// the headers of the groups of the page
    group_font: HFONT,
    refresh: Box<dyn Fn() -> Window<C, S>>,
    /// the sizes of the page at the window's scale, and the most rows a group shows before it folds
    page: Page,
    collapse_after: usize,
    /// the tabs of the window and the one chosen; `sections` are those of the chosen tab. The bar shows only with two
    /// or more, and the parts of it each name takes
    tabs: Vec<Tab<C, S>>,
    tab: usize,
    tab_spans: Vec<(i32, i32)>,
    /// beside the name of the window: the plus of a new chat; at the bottom of the column: its bar of buttons; and the
    /// part of the frame under the pointer
    add: Option<C>,
    bar: Vec<BarButton<C>>,
    hot: Option<Hot>,
    /// the text field of a tab that has one, its colours, and the command its line is sent as
    edit: HWND,
    edit_brush: windows_sys::Win32::Graphics::Gdi::HBRUSH,
    send: Option<Box<dyn Fn(attachment::Submission) -> C>>,
    attachment: attachment::Draft,
    /// a column of chats: how far it is scrolled, the chat clicked whose switch is on its way, and the number of rows
    /// the page had when its older lines were asked for (asked once per page)
    scroll: i32,
    pending: Option<String>,
    older_asked: Option<usize>,
    /// the button beside the text field: the words and the command of the app of the chat on the page, and its width
    /// the buttons of the band of the chat on the page (ChatSection::band)
    app: Vec<(String, C)>,
    app_w: Vec<i32>,
    /// the button left of the field: the app of the chat on the page (ChatSection::handoff), and its width
    handoff: Option<(String, C)>,
    handoff_w: i32,
    /// the window draws its own frame (own_frame), and whether it is maximised now
    frame: bool,
    zoomed: bool,
    /// the main window: the button in the left corner that hides the column (sidebar_toggle), the width the column
    /// comes back at (the one it was dragged to), and whether its edge is held by the pointer now
    sidebar: bool,
    column: i32,
    resizing: bool,
}

/// What of the frame of the column and of the band is under the pointer, besides a row: the plus beside the name, a
/// button of the bar (its chevron or not), the microphone or the «⋯» of a row, the send arrow, a button under the field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hot {
    Add,
    /// a button of the frame of a window of its own: minimise, maximise, close
    Caption(usize),
    Bar(usize, bool),
    Mic(usize),
    Menu(usize),
    Handoff,
    Attach,
    RemoveAttachment,
    Send,
    Band(usize),
    /// the button in the left corner that hides and shows the column
    Sidebar,
}

impl<C: Act, S: Slide<Act = C>> Nav<C, S> {
    /// The width and height of a button of the frame (caption_spans).
    fn caption_button(m: &Metrics) -> (i32, i32) {
        (m.row_h + 2 * m.pad, m.row_h + m.pad)
    }
    fn top(&self, m: &Metrics) -> i32 {
        column_top(m, self.add.is_some())
    }
    /// The step of an item of the column: two lines in a column of chats.
    fn step(&self, m: &Metrics) -> i32 {
        nav_step(m, self.sections.iter().any(|x| x.chat.is_some()))
    }
    /// The chosen section is a chat: its page keeps to its last line.
    fn on_chat(&self) -> bool {
        self.sections.get(self.chosen).is_some_and(|x| x.chat.is_some())
    }
    /// The band of the text field at the bottom of the page of the chosen tab.
    fn band(&self, m: &Metrics) -> i32 {
        input_band(self.tabs.get(self.tab).is_some_and(|t| t.input.is_some()), m)
    }
    fn attachment_chat(&self) -> Option<&str> {
        self.tabs.get(self.tab)?.input.as_ref()?;
        self.sections.get(self.chosen).filter(|section| section.chat.is_some()).map(|section| section.id.as_str())
    }

    fn sync_attachment(&mut self) {
        let chat = self.attachment_chat().map(str::to_owned);
        self.attachment.sync_chat(chat.as_deref());
    }
    /// The field with its send arrow and the buttons under it, in the page's own coordinates.
    fn band_layout(&self, m: &Metrics) -> BandLayout {
        let (left, right) = (self.page.margin, self.client.0 - self.width - self.page.margin);
        // the app's button under the field only while it fits beside the model's
        let models: i32 = self.app_w.iter().map(|w| w + self.page.inner).sum();
        let handoff = if self.handoff.is_some() && right - left - models - self.handoff_w >= 2 * m.row_h { self.handoff_w } else { 0 };
        band_layout(left, right, m.row_h, &self.app_w, self.page.inner, handoff)
    }
    /// The middles of the two lines of the band: the field's, and the buttons' under it.
    fn band_lines(&self, m: &Metrics) -> (i32, i32) {
        let top = self.client.1 - self.band(m) + m.pad;
        (top + m.row_h / 2, top + m.row_h + 2 * m.pad + m.row_h / 2)
    }
    /// Where the tabs start on the page: after the button that hides the column while the column is hidden.
    fn tabs_left(&self, m: &Metrics) -> i32 {
        if self.sidebar && self.width == 0 { self.page.margin.max(sidebar_toggle(m).2 + m.pad) } else { self.page.margin }
    }
    /// The button in the corner pressed: the column hides whole, or comes back at the width it had.
    fn toggle_column(&mut self) {
        if self.width > 0 {
            (self.column, self.width) = (self.width, 0);
        } else {
            self.width = self.column;
        }
        (self.hover, self.hot, self.resizing) = (None, None, false);
    }
    /// The strip of the bar at the bottom of the column.
    fn footer_h(&self, m: &Metrics) -> i32 {
        if self.bar.is_empty() { 0 } else { m.row_h + 2 * m.pad }
    }
    /// The buttons of the bar and their chevrons, from the left of the column.
    fn bar_spans(&self, m: &Metrics) -> Vec<((i32, i32), Option<(i32, i32)>)> {
        let more: Vec<bool> = self.bar.iter().map(|b| b.more.is_some()).collect();
        bar_spans(m.pad * 2, m.row_h, m.row_h / 2, m.pad, &more)
    }
    /// The tab `i` is chosen: its sections in the column from its top, the first of them on the page. The column of
    /// the chats may have been scrolled far down: kept, it would hide the one section of another tab above the window.
    fn choose_tab(&mut self, i: usize) {
        self.tab = i.min(self.tabs.len().saturating_sub(1));
        self.sections = self.tabs.get(self.tab).map(|t| t.sections.clone()).unwrap_or_default();
        (self.chosen, self.scroll, self.hover, self.hot) = (0, 0, None, None);
    }
}

impl<C: Act, S: Slide<Act = C>> State<C, S> {
    /// The window's size: as wide as the content, as tall as it or its share of the screen.
    fn position(&self) -> (i32, i32) {
        match self.hint {
            Some(at) => {
                // the row of tabs grows above the body, which stays where it stood (HintPlacement::origin)
                let tabs_h = self.rows.iter().find(|r| matches!(r.kind, RowKind::HintTabs { .. })).map_or(0, |r| r.height);
                at.origin(self.view(), tabs_h, self.metrics.row_h, self.work, self.metrics.pad * 2)
            }
            None => place(self.cursor, self.view(), self.work),
        }
    }

    fn view(&self) -> (i32, i32) {
        if let Some(nav) = &self.nav {
            return (self.size.0, nav.client.1 - nav.band(&self.metrics));
        }
        if let Some(HintPlacement::Frame { height, .. }) = self.hint {
            return (self.size.0, height);
        }
        (self.size.0, view_height(self.size.1, self.work.3 - self.work.1, self.max_share))
    }
    fn footer_strip(&self) -> Option<(i32, i32)> {
        let row = self.rows.last().filter(|row| matches!(row.kind, RowKind::HintFooter { .. }))?;
        Some((row.top, (self.view().1 - (self.size.1 - row.top)).max(0)))
    }

    fn row_hit(&self, x: i32, y: i32) -> Option<usize> {
        if self.footer_strip().is_some_and(|(_, top)| y >= top) {
            return None;
        }
        let i = hit(&self.rows, &self.metrics, content_y(y, self.scroll, self.head_bottom()))?;
        if matches!(self.rows[i].kind, RowKind::Choice { .. }) {
            let pad = self.metrics.pad;
            let content_y = content_y(y, self.scroll, self.head_bottom());
            if !(pad..self.size.0 - pad).contains(&x) || content_y >= self.rows[i].top + self.metrics.row_h {
                return None;
            }
        }
        Some(i)
    }

    fn footer_hit(&self, x: i32, y: i32) -> Option<bool> {
        let (_, top) = self.footer_strip()?;
        let m = self.metrics;
        if !(top + m.pad..top + m.pad + m.row_h).contains(&y) {
            return None;
        }
        footer_button_at(x, footer_spans(self.size.0, m.pad))
    }

    fn head_bottom(&self) -> i32 {
        if self.metrics.head_h > 0 { self.metrics.pad + self.metrics.head_h } else { 0 }
    }
}

thread_local! {
    // the open popup stays at a click elsewhere and at Escape: only its own button closes it
    static HINT_OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static KEEP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static WINDOW_HANDOFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static WINDOW_TRACE: std::cell::Cell<Option<fn(&str)>> = const { std::cell::Cell::new(None) };
}

pub fn trace_windows(log: fn(&str)) {
    WINDOW_TRACE.with(|trace| trace.set(Some(log)));
}

fn window_trace(message: impl FnOnce() -> String) {
    if let Some(log) = WINDOW_TRACE.with(|trace| trace.get()) {
        log(&message());
    }
}

fn trace_activation(label: &str, hwnd: HWND, requested: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsWindowVisible};
    window_trace(|| {
        let (visible, foreground) = unsafe { (IsWindowVisible(hwnd) != 0, GetForegroundWindow() == hwnd) };
        format!("{label}: activation accepted={requested}, visible={visible}, foreground={foreground}")
    });
}

/// The popup just shown stays until its own button (a click elsewhere and Escape do not close it). Call it after
/// show: the flag goes with that popup.
pub fn keep_open(on: bool) {
    KEEP.with(|k| k.set(on));
}

/// Whether the open popup is kept.
pub fn kept() -> bool {
    KEEP.with(|k| k.get())
}

/// Closes the current hint without closing an ordinary menu.
pub fn hint_is_open() -> bool {
    HINT_OPEN.with(|h| h.get())
}

pub fn close_hint() {
    if hint_is_open() {
        close();
    }
}

/// Close the transient menu after an ordinary window has taken over.
pub fn finish_window_handoff(opened: bool) {
    WINDOW_HANDOFF.with(|h| h.set(false));
    if opened && !hint_is_open() {
        close();
    }
    window_trace(|| {
        use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
        let foreground = unsafe { GetForegroundWindow() };
        let active = if !foreground.is_null() && window_of(MAIN_KIND).with(|w| w.get() == foreground) {
            "chat"
        } else if !foreground.is_null() && window_of(SETTINGS_KIND).with(|w| w.get() == foreground) {
            "settings"
        } else {
            "other"
        };
        format!("window handoff ended: opened={opened}, foreground={active}")
    });
}


fn forget_keep() {
    HINT_OPEN.with(|h| h.set(false));
    KEEP.with(|k| k.set(false));
    WINDOW_HANDOFF.with(|h| h.set(false));
}

/// The time of a hint (the author, 2026-12-05): it stands still while the pointer is over the hint and goes on from
/// where it stood when the pointer leaves. Its close, its countdown ring and the board's choice of a first button all
/// count on it, one clock for all of them.
pub struct PopupClock {
    last: Instant,
    time: Instant,
    hovered: bool,
}

impl PopupClock {
    pub fn new(now: Instant) -> Self {
        Self { last: now, time: now, hovered: false }
    }

    /// The time of the hint at `now`, with the pointer over it (`hovered`) or not. The span since the last sample goes
    /// by as the pointer was at its start: a span begun under the pointer adds nothing.
    pub fn sample(&mut self, now: Instant, hovered: bool) -> Instant {
        if !self.hovered {
            self.time += now.saturating_duration_since(self.last);
        }
        self.last = now;
        self.hovered = hovered;
        self.time
    }
}

/// Whether the pointer is over the hint on the screen: the board of the hints counts its time by it (PopupClock).
pub fn hint_hovered() -> bool {
    hint_is_open() && unsafe { pointer_over(find_window()) }
}

/// Whether the pointer is over a window.
unsafe fn pointer_over(hwnd: HWND) -> bool {
    let mut cursor = POINT { x: 0, y: 0 };
    let mut bounds: RECT = std::mem::zeroed();
    !hwnd.is_null() && GetCursorPos(&mut cursor) != 0 && GetWindowRect(hwnd, &mut bounds) != 0
        && cursor.x >= bounds.left && cursor.x < bounds.right
        && cursor.y >= bounds.top && cursor.y < bounds.bottom
}

/// Whether a popup of this thread is on the screen.
pub fn is_open() -> bool {
    !find_window().is_null()
}

thread_local! {
    // the state of the open popup, of the program's own types: the window procedure of those types reads it back
    static POPUP: RefCell<Option<Box<dyn std::any::Any>>> = const { RefCell::new(None) };
    static WINDOW: std::cell::Cell<HWND> = const { std::cell::Cell::new(null_mut()) };
    // the settings window lives beside the menu and the hints: a slot of its own
    static SETTINGS: RefCell<Option<Box<dyn std::any::Any>>> = const { RefCell::new(None) };
    static SETTINGS_WINDOW: std::cell::Cell<HWND> = const { std::cell::Cell::new(null_mut()) };
    // the main window, beside both
    static MAIN: RefCell<Option<Box<dyn std::any::Any>>> = const { RefCell::new(None) };
    static MAIN_WINDOW: std::cell::Cell<HWND> = const { std::cell::Cell::new(null_mut()) };
    // the window procedure of the text field before Daimo's, called for all it does not take itself
    static EDIT_PROC: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}

/// The kinds of the windows of rows: a menu or a hint, the settings window, the main window.
const MENU: u8 = 0;
const SETTINGS_KIND: u8 = 1;
const MAIN_KIND: u8 = 2;

type Slot = std::thread::LocalKey<RefCell<Option<Box<dyn std::any::Any>>>>;

/// The state of the window of a kind.
fn slot(kind: u8) -> &'static Slot {
    match kind {
        SETTINGS_KIND => &SETTINGS,
        MAIN_KIND => &MAIN,
        _ => &POPUP,
    }
}

fn window_of(kind: u8) -> &'static std::thread::LocalKey<std::cell::Cell<HWND>> {
    match kind {
        SETTINGS_KIND => &SETTINGS_WINDOW,
        MAIN_KIND => &MAIN_WINDOW,
        _ => &WINDOW,
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn scaled(m: &Metrics, k: f32) -> Metrics {
    let f = |v: i32| (v as f32 * k).round() as i32;
    Metrics {
        pad: f(m.pad),
        row_h: f(m.row_h),
        sep_h: f(m.sep_h),
        indent: f(m.indent),
        gutter: f(m.gutter),
        arrow: f(m.arrow),
        min_w: f(m.min_w),
        head_h: f(m.head_h),
        slide_h: f(m.slide_h),
        line2: f(m.line2),
    }
}

/// Whether Windows is set to dark apps (Settings, Personalization, Colours).
pub fn system_dark() -> bool {
    let (sub, name) = (wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"), wide("AppsUseLightTheme"));
    let (mut value, mut len) = (1u32, 4u32);
    // SAFETY: the buffers outlive the call and `len` is the size of `value`
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            sub.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&mut value as *mut u32).cast::<c_void>(),
            &mut len,
        )
    };
    status == 0 && value == 0
}

fn text_width(hdc: HDC, text: &str) -> i32 {
    let w: Vec<u16> = text.encode_utf16().collect();
    let mut size = SIZE { cx: 0, cy: 0 };
    // SAFETY: `w` and `size` are valid for the call
    unsafe { GetTextExtentPoint32W(hdc, w.as_ptr(), w.len() as i32, &mut size) };
    size.cx
}

/// Opens the popup at the cursor with these entries; whatever was open is closed. A click on an item sends its
/// command on `tx`.
#[allow(clippy::too_many_arguments)]
pub fn show<C: Act, S: Slide<Act = C>>(
    entries: Vec<Entry<C, S>>,
    palette: Palette,
    tx: UnboundedSender<C>,
    status: Box<dyn Fn() -> crate::tray::State>,
    subtitle: String,
    locale: String,
    refresh: Box<dyn Fn() -> (Vec<Entry<C, S>>, String)>,
    every: std::time::Duration,
    max_share: f32,
) {
    show_titled(entries, palette, tx, status, subtitle, locale, refresh, every, max_share, None)
}

/// The same with the first line of the header in the program's own words (the installer says what it does, not the
/// state of the tutor's ring).
#[allow(clippy::too_many_arguments)]
pub fn show_titled<C: Act, S: Slide<Act = C>>(
    entries: Vec<Entry<C, S>>,
    palette: Palette,
    tx: UnboundedSender<C>,
    status: Box<dyn Fn() -> crate::tray::State>,
    subtitle: String,
    locale: String,
    refresh: Box<dyn Fn() -> (Vec<Entry<C, S>>, String)>,
    every: std::time::Duration,
    max_share: f32,
    title: Option<Box<dyn Fn() -> String>>,
) {
    show_popup(entries, palette, tx, Some(status), subtitle, locale, Some(refresh), every, max_share, title, None, None);
}

/// A context menu attached to a row, with no tray status header.
pub fn show_context<C: Act, S: Slide<Act = C>>(
    entries: Vec<Entry<C, S>>,
    palette: Palette,
    tx: UnboundedSender<C>,
    refresh: Box<dyn Fn() -> (Vec<Entry<C, S>>, String)>,
    every: std::time::Duration,
    max_share: f32,
) {
    show_popup(entries, palette, tx, None, String::new(), String::new(), Some(refresh), every, max_share, None, None, None);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HintPlacement {
    Top,
    Bottom,
    Left,
    Right,
    Center,
    Frame { x: i32, y: i32, width: i32, height: i32 },
}

impl HintPlacement {
    fn position(self, size: (i32, i32), work: (i32, i32, i32, i32), margin: i32) -> (i32, i32) {
        let (l, t, r, b) = work;
        let (w, h) = size;
        let center = (l + (r - l - w) / 2, t + (b - t - h) / 2);
        match self {
            Self::Top => (center.0, t + margin),
            Self::Bottom => (center.0, b - h - margin),
            Self::Left => (l + margin, center.1),
            Self::Right => (r - w - margin, center.1),
            Self::Center => center,
            Self::Frame { x, y, .. } => (x, y),
        }
    }

    /// Where a hint of `size` stands when `tabs_h` of it is its row of tabs: its body is placed as if alone, with
    /// `reserve` kept above it at the top for a row of tabs, and the tabs grow above the body, so the body stays when
    /// they come or go. An exact frame stays exact.
    pub fn origin(self, size: (i32, i32), tabs_h: i32, reserve: i32, work: (i32, i32, i32, i32), margin: i32) -> (i32, i32) {
        if let Self::Frame { x, y, .. } = self {
            return (x, y);
        }
        let body = (size.0, size.1 - tabs_h);
        let (x, y) = self.position(body, work, margin);
        let y = if self == Self::Top { y + reserve } else { y };
        (x, y - tabs_h)
    }
}

pub fn show_hint<C: Act, S: Slide<Act = C>>(
    entries: Vec<Entry<C, S>>,
    palette: Palette,
    tx: UnboundedSender<C>,
    at: HintPlacement,
    duration: Option<std::time::Duration>,
    max_share: f32,
) {
    show_popup(entries, palette, tx, None, String::new(), String::new(),
        None, std::time::Duration::ZERO, max_share, None, Some(at), duration);
}

/// The settings window at 100 % scale: its inside and its column of sections. The rows at the right are the rows of a
/// menu with the menu's metrics.
const SETTINGS_SIZE: (i32, i32) = (860, 620);
const NAV_W: i32 = 240;
/// The narrowest column and the narrowest page its edge may be dragged to, at 100 % scale.
const NAV_MIN_W: i32 = 180;
const PAGE_MIN_W: i32 = 420;

/// The button that hides and shows the column of the main window, as «Hide sidebar» of the Claude app: a square of a
/// row's height in the left corner of the top, in the middle of the band of the window's name. Left, top, right,
/// bottom in the window.
pub fn sidebar_toggle(m: &Metrics) -> (i32, i32, i32, i32) {
    let (left, middle) = (m.pad * 2, m.pad + m.head_h / 2);
    (left, middle - m.row_h / 2, left + m.row_h, middle + m.row_h / 2)
}

/// Where the name of the window starts in its column: after the button that hides the column, when there is one.
pub fn title_left(m: &Metrics, sidebar: bool) -> i32 {
    if sidebar { sidebar_toggle(m).2 + m.pad } else { m.pad * 3 }
}

/// Whether the pointer at `x` holds the edge of a column `width` wide: half a pad either side of its line.
pub fn on_column_edge(x: i32, width: i32, m: &Metrics) -> bool {
    width > 0 && (x - width).abs() <= m.pad / 2
}

/// The width of the column with its edge dragged to `x` in a window `client` wide at `scale`: between the narrowest
/// column and the narrowest page.
pub fn column_dragged(x: i32, client: i32, scale: f32) -> i32 {
    let px = |v: i32| (v as f32 * scale).round() as i32;
    x.min(client - px(PAGE_MIN_W)).max(px(NAV_MIN_W))
}
const TITLE_PX: i32 = 20;
const SETTINGS_CLASS: &str = "TutorSettings";

/// The main window at 100 % scale: its inside. Its column is that of the settings window.
const MAIN_SIZE: (i32, i32) = (1040, 700);
const MAIN_CLASS: &str = "TutorMain";

/// Whether the settings window is on the screen.
pub fn settings_open() -> bool {
    !SETTINGS_WINDOW.with(|w| w.get()).is_null()
}

/// Whether the main window is on the screen.
pub fn main_open() -> bool {
    !MAIN_WINDOW.with(|w| w.get()).is_null()
}

/// Opens the settings window at the section `chosen` (its id), in the middle of the screen, beside the menu and the
/// hints: the sections in a narrow column at the left, the rows of the chosen one at the right, drawn and clicked as
/// the rows of the menu. Opened already, it comes to the front at that section. `refresh` gives the sections and the
/// window's name again every `every`, so that a choice shows checked at once. A group of the page with more rows than
/// `collapse_after` folds into a header that opens (config.json settings_window.collapse_after).
#[allow(clippy::too_many_arguments)]
pub fn show_settings<C: Act, S: Slide<Act = C>>(
    sections: Vec<Section<C, S>>,
    chosen: &str,
    title: String,
    palette: Palette,
    tx: UnboundedSender<C>,
    refresh: Box<dyn Fn() -> (Vec<Section<C, S>>, String)>,
    every: std::time::Duration,
    collapse_after: usize,
) {
    let one = |sections: Vec<Section<C, S>>, title: String| Window { title, tabs: vec![Tab { id: String::new(), label: String::new(), sections, input: None }], add: None, bar: Vec::new() };
    let window = one(sections, title);
    let refresh = Box::new(move || {
        let (sections, title) = refresh();
        one(sections, title)
    });
    show_window::<C, S, SETTINGS_KIND>(window, "", chosen, palette, tx, refresh, every, collapse_after, String::new(), None);
}

/// Opens the main window, or brings it to the front: the tabs in the bar at the top of its page (the chat, the commands,
/// the memory, the tools), the sections of the chosen tab in the column (the chats), their rows on the page, the model
/// and the gear at the bottom of the column, and on a tab with a text field the field at the bottom of its page. Enter
/// in the field sends `send(line)` on `tx`, the same way a spoken phrase goes. The rest is the settings window's.
#[allow(clippy::too_many_arguments)]
pub fn show_main<C: Act, S: Slide<Act = C>>(
    window: Window<C, S>,
    tab: &str,
    palette: Palette,
    tx: UnboundedSender<C>,
    refresh: Box<dyn Fn() -> Window<C, S>>,
    every: std::time::Duration,
    collapse_after: usize,
    locale: String,
    send: Box<dyn Fn(attachment::Submission) -> C>,
) {
    show_window::<C, S, MAIN_KIND>(window, tab, "", palette, tx, refresh, every, collapse_after, locale, Some(send));
}

#[allow(clippy::too_many_arguments)]
fn show_window<C: Act, S: Slide<Act = C>, const K: u8>(
    window: Window<C, S>,
    tab: &str,
    chosen: &str,
    palette: Palette,
    tx: UnboundedSender<C>,
    refresh: Box<dyn Fn() -> Window<C, S>>,
    every: std::time::Duration,
    collapse_after: usize,
    locale: String,
    send: Option<Box<dyn Fn(attachment::Submission) -> C>>,
) {
    let name = if K == MAIN_KIND { "chat" } else { "settings" };
    let tab_at = window.tabs.iter().position(|t| t.id == tab).unwrap_or(0);
    let sections = window.tabs.get(tab_at).map(|t| t.sections.clone()).unwrap_or_default();
    let at = follow(&sections, chosen, None).0;
    // SAFETY: plain Win32 calls on this thread; every pointer lives through its call
    unsafe {
        let open = window_of(K).with(|w| w.get());
        if !open.is_null() {
            slot(K).with(|p| {
                if let Some(s) = p.borrow_mut().as_mut().and_then(|b| b.downcast_mut::<State<C, S>>()) {
                    s.locale = locale.clone();
                    if let Some(nav) = s.nav.as_mut() {
                        if !tab.is_empty() {
                            nav.choose_tab(tab_at);
                        }
                        nav.chosen = if tab.is_empty() { at } else { follow(&nav.sections, chosen, None).0 }.min(nav.sections.len().saturating_sub(1));
                        s.entries = nav.sections.get(nav.chosen).map(|x| x.rows.clone()).unwrap_or_default();
                        s.open.clear();
                        s.dropped = None;
                        s.scroll = 0;
                        relayout(s);
                        to_end(s);
                    }
                }
            });
            // a window put down in the taskbar comes back as it was: SW_SHOW alone leaves it there
            ShowWindow(open, if IsIconic(open) != 0 { SW_RESTORE } else { SW_SHOW });
            let activated = SetForegroundWindow(open) != 0;
            trace_activation(&format!("{name} restored"), open, activated);
            InvalidateRect(open, null(), 0);
            return;
        }
        SetThreadDpiAwarenessContext(-4isize as *mut c_void);
        let mut cursor = POINT { x: 0, y: 0 };
        GetCursorPos(&mut cursor);
        let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(monitor, &mut info);
        let w = info.rcWork;
        let work = (w.left, w.top, w.right, w.bottom);
        let hinst = GetModuleHandleW(null());
        let class = wide(if K == MAIN_KIND { MAIN_CLASS } else { SETTINGS_CLASS });
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(proc::<C, S, K>),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: null_mut(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class.as_ptr(),
        };
        RegisterClassW(&wc); // a second registration fails, which is fine
        let probe = CreateWindowExW(WS_EX_TOOLWINDOW, class.as_ptr(), null(), WS_POPUP, cursor.x, cursor.y, 1, 1, null_mut(), null_mut(), hinst, null());
        let dpi = GetDpiForWindow(probe).max(96);
        DestroyWindow(probe);
        let scale = dpi as f32 / 96.0;
        let px = |v: i32| (v as f32 * scale).round() as i32;
        let metrics = scaled(&METRICS, scale);
        let font = CreateFontW(-px(FONT_PX), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr());
        let small = CreateFontW(-px(SMALL_PX), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr());
        let title_font = CreateFontW(-px(TITLE_PX), 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr());
        let group_font = CreateFontW(-px(FONT_PX), 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr());
        let size = if K == MAIN_KIND { MAIN_SIZE } else { SETTINGS_SIZE };
        let client = (px(size.0).min(work.2 - work.0), px(size.1).min(work.3 - work.1));
        let entries = sections.get(at).map(|x| x.rows.clone()).unwrap_or_default();
        let Window { title, tabs, add, bar } = window;
        let caption = title.clone();
        let edit_brush = CreateSolidBrush(crate::theme::Rgb::mix(palette.bg, palette.hover, 0.5).colorref());
        let nav = Nav {
            sections, chosen: at, hover: None, width: px(NAV_W), client, title, title_font, group_font, refresh,
            page: PAGE.scaled(scale), collapse_after, tabs, tab: tab_at, tab_spans: Vec::new(), add, bar, hot: None,
            edit: null_mut(), edit_brush, send, attachment: attachment::Draft::default(),
            scroll: 0, pending: None, older_asked: None, app: Vec::new(), app_w: Vec::new(), handoff: None, handoff_w: 0, frame: own_frame(K), zoomed: false,
            sidebar: K == MAIN_KIND, column: px(NAV_W), resizing: false,
        };
        let mut state = State {
            entries,
            rows: Vec::new(),
            open: HashSet::new(),
            timed: None,
            clock: PopupClock::new(Instant::now()),
            hint: None,
            hover: None,
            footer_hover: None,
            palette,
            metrics,
            scale,
            font,
            small,
            tx,
            size: (0, 0),
            cursor: corner(work),
            work,
            glide: Glide::default(),
            status: Box::new(|| unreachable!("the settings window has no ring")),
            ring: crate::tray::Animator::default(),
            key: None,
            icon: Vec::new(),
            icon_px: 0,
            status_text: String::new(),
            locale,
            subtitle: String::new(),
            born: Instant::now(),
            last: Instant::now(),
            alpha: 255,
            layered: false,
            drag: None,
            refresh: None,
            title: None,
            every,
            refreshed: Instant::now(),
            scroll: 0,
            max_share: 1.0,
            nav: Some(nav),
            dropped: None,
            pointer: 0,
            painted: Glide::default(),
            dirty: true,
            thumb_grab: None,
        };
        relayout(&mut state);
        to_end(&mut state);
        tick(&mut state);
        slot(K).with(|p| *p.borrow_mut() = Some(Box::new(state)));
        // a window of its own, with the title bar of Windows: it moves, goes to the taskbar and closes by its cross
        let style = style_of(K);
        let mut frame = rect(0, 0, client.0, client.1);
        // a window of its own frame is all inside (WM_NCCALCSIZE)
        if !own_frame(K) {
            AdjustWindowRectExForDpi(&mut frame, style, 0, 0, dpi);
        }
        let (fw, fh) = (frame.right - frame.left, frame.bottom - frame.top);
        let (x, y) = (work.0 + (work.2 - work.0 - fw) / 2, work.1 + (work.3 - work.1 - fh) / 2);
        let hwnd = CreateWindowExW(0, class.as_ptr(), wide(&caption).as_ptr(), style, x, y, fw, fh, null_mut(), null_mut(), hinst, null());
        if hwnd.is_null() {
            let error = windows_sys::Win32::Foundation::GetLastError();
            window_trace(|| format!("{name}: CreateWindowExW failed with {error}"));
            slot(K).with(|p| *p.borrow_mut() = None);
            return;
        }
        // the title bar in the palette of the menu where Windows 11 knows how: dark mode, its colour, its words
        let dark = i32::from(u32::from(palette.bg.0) + u32::from(palette.bg.1) + u32::from(palette.bg.2) < 3 * 128);
        DwmSetWindowAttribute(hwnd, 20, (&dark as *const i32).cast(), 4);
        let (bar, words, border) = (palette.bg.colorref(), palette.text.colorref(), palette.border.colorref());
        DwmSetWindowAttribute(hwnd, 35, (&bar as *const u32).cast(), 4);
        DwmSetWindowAttribute(hwnd, 36, (&words as *const u32).cast(), 4);
        DwmSetWindowAttribute(hwnd, 34, (&border as *const u32).cast(), 4);
        window_of(K).with(|w| w.set(hwnd));
        if own_frame(K) {
            use windows_sys::Win32::UI::WindowsAndMessaging::{SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE};
            SetWindowPos(hwnd, null_mut(), 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        if K == MAIN_KIND {
            DragAcceptFiles(hwnd, 1);
            make_edit::<C, S>(hwnd, K);
        }
        // The launcher starts Daimo hidden. Its startup show state can override the first ShowWindow call.
        use windows_sys::Win32::UI::WindowsAndMessaging::{SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW};
        SetWindowPos(hwnd, null_mut(), 0, 0, 0, 0, SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOMOVE | SWP_NOSIZE);
        SetTimer(hwnd, TIMER, 16, None);
        let activated = SetForegroundWindow(hwnd) != 0;
        SetFocus(hwnd);
        trace_activation(&format!("{name} created"), hwnd, activated);
    }
}

#[allow(clippy::too_many_arguments)]
fn show_popup<C: Act, S: Slide<Act = C>>(
    entries: Vec<Entry<C, S>>,
    palette: Palette,
    tx: UnboundedSender<C>,
    status: Option<Box<dyn Fn() -> crate::tray::State>>,
    subtitle: String,
    locale: String,
    refresh: Option<Box<dyn Fn() -> (Vec<Entry<C, S>>, String)>>,
    every: std::time::Duration,
    max_share: f32,
    title: Option<Box<dyn Fn() -> String>>,
    hint: Option<HintPlacement>,
    duration: Option<std::time::Duration>,
) {
    close();
    // SAFETY: plain Win32 calls on this thread; every pointer lives through its call
    unsafe {
        // only this thread draws crisp at any scale; the rest of the process stays as it was
        SetThreadDpiAwarenessContext(-4isize as *mut c_void);
        let mut cursor = POINT { x: 0, y: 0 };
        GetCursorPos(&mut cursor);
        let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(monitor, &mut info);
        let w = info.rcWork;
        let work = (w.left, w.top, w.right, w.bottom);

        let hinst = GetModuleHandleW(null());
        let class = wide(CLASS);
        let wc = WNDCLASSW {
            style: CS_DROPSHADOW,
            lpfnWndProc: Some(proc::<C, S, MENU>),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: null_mut(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class.as_ptr(),
        };
        RegisterClassW(&wc); // a second registration fails, which is fine

        // the window first, then its scale: the dpi is the window's
        let probe = CreateWindowExW(WS_EX_TOOLWINDOW, class.as_ptr(), null(), WS_POPUP, cursor.x, cursor.y, 1, 1, null_mut(), null_mut(), hinst, null());
        let scale = GetDpiForWindow(probe).max(96) as f32 / 96.0;
        DestroyWindow(probe);

        let mut metrics = scaled(&METRICS, scale);
        if status.is_none() {
            metrics.head_h = 0;
        }
        if hint.is_some() {
            metrics.min_w = (HINT_MIN_W_PX as f32 * scale).round() as i32;
            metrics.pad = (HINT_PAD_PX as f32 * scale).round() as i32;
            metrics.row_h = (HINT_ROW_PX as f32 * scale).round() as i32;
        }
        let font = CreateFontW(
            -((if hint.is_some() { HINT_FONT_PX } else { FONT_PX } as f32 * scale).round() as i32),
            0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0,
            wide("Segoe UI").as_ptr(),
        );
        let small = CreateFontW(
            -((SMALL_PX as f32 * scale).round() as i32),
            0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0,
            wide("Segoe UI").as_ptr(),
        );
        // a group the program asked to show unfolded (the models, when Daimo has none to think with)
        let open = if hint.is_some() {
            HashSet::new()
        } else {
            unfolded(&entries, UNFOLD.lock().unwrap().take().as_deref())
        };
        let duration = if hint.is_some() { duration } else { CLOSE_AFTER.lock().unwrap().take() };
        let opened = Instant::now();
        let mut state = State {
            entries,
            rows: Vec::new(),
            open,
            timed: duration.map(|d| (opened, d)),
            clock: PopupClock::new(opened),
            hint,
            hover: None,
            footer_hover: None,
            palette,
            metrics,
            scale,
            font,
            small,
            tx,
            size: (0, 0),
            // by the clock, wherever the pointer is (testers, 2026-11-25), unless a click in a window opened it
            cursor: anchor(NEXT_OPENER.with(|o| o.replace(Opener::Clock)), (cursor.x, cursor.y), work),
            work,
            glide: Glide::default(),
            status: status.unwrap_or_else(|| Box::new(|| unreachable!("the popup has no status header"))),
            ring: crate::tray::Animator::default(),
            key: None,
            icon: Vec::new(),
            icon_px: (ICON_PX as f32 * scale).round() as i32,
            status_text: String::new(),
            locale,
            subtitle,
            born: Instant::now(),
            last: Instant::now(),
            alpha: 0,
            layered: true,
            drag: None,
            refresh,
            title,
            every,
            refreshed: Instant::now(),
            scroll: 0,
            max_share,
            nav: None,
            dropped: None,
            pointer: 0,
            painted: Glide::default(),
            dirty: true,
            thumb_grab: None,
        };
        relayout(&mut state);
        tick(&mut state);
        let (pos, size) = (state.position(), state.view());
        POPUP.with(|p| *p.borrow_mut() = Some(Box::new(state)));
        let title = wide(if hint.is_some() { "Daimo" } else { "" });
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            pos.0,
            pos.1,
            size.0,
            size.1,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );
        if hwnd.is_null() {
            POPUP.with(|p| *p.borrow_mut() = None);
            return;
        }
        // rounded corners and the border colour where Windows 11 knows them; elsewhere the frame is drawn by hand
        let round = 2i32;
        DwmSetWindowAttribute(hwnd, 33, (&round as *const i32).cast(), 4);
        let border = palette.border.colorref();
        DwmSetWindowAttribute(hwnd, 34, (&border as *const u32).cast(), 4);
        SetLayeredWindowAttributes(hwnd, 0, 0, LWA_ALPHA);
        WINDOW.with(|w| w.set(hwnd));
        HINT_OPEN.with(|h| h.set(hint.is_some()));
        ShowWindow(hwnd, SW_SHOW);
        SetTimer(hwnd, TIMER, 16, None);
        let activated = SetForegroundWindow(hwnd) != 0;
        SetFocus(hwnd);
        if hint.is_none() {
            trace_activation("menu shown", hwnd, activated);
        }
    }
}

fn close() {
    let hwnd = find_window();
    if !hwnd.is_null() {
        // SAFETY: a window of this thread that is still there
        unsafe { DestroyWindow(hwnd) };
    }
}

fn find_window() -> HWND {
    WINDOW.with(|w| w.get())
}

/// Rows and size from the entries and the open submenus (the font is measured on the screen's own context).
/// The entries read again when it is time: when they changed, the rows are laid out anew (the open submenus stay
/// open) and the new place and size of the window come back.
fn renew<C: Act, S: Slide<Act = C>>(s: &mut State<C, S>) -> Option<(i32, i32, i32, i32)> {
    if s.refreshed.elapsed() < s.every || s.drag.is_some() {
        return None;
    }
    s.refreshed = Instant::now();
    if let Some(nav) = &mut s.nav {
        let Window { title, tabs, add, bar } = (nav.refresh)();
        let frame_moved = nav.title != title || nav.tabs != tabs || nav.add != add || nav.bar != bar;
        let sections = tabs.get(nav.tab.min(tabs.len().saturating_sub(1))).map(|t| t.sections.clone()).unwrap_or_default();
        nav.title = title;
        nav.tabs = tabs;
        nav.add = add;
        nav.bar = bar;
        nav.tab = nav.tab.min(nav.tabs.len().saturating_sub(1));
        // the page keeps its section by id, follows the chat Daimo shows, and keeps a clicked one while it opens
        let previous = nav.sections.get(nav.chosen);
        let before = previous.map(|x| x.id.as_str()).unwrap_or_default();
        let (at, arrived) = follow(&sections, before, nav.pending.as_deref());
        if arrived {
            nav.pending = None;
        }
        nav.chosen = at.min(sections.len().saturating_sub(1));
        let next = sections.get(nav.chosen);
        let moved = next.is_none_or(|x| x.id != before);
        let before_chat = previous.and_then(|x| x.chat.as_ref());
        let next_chat = next.and_then(|x| x.chat.as_ref());
        let controls_changed = before_chat.map(|c| (&c.band, &c.handoff))
            != next_chat.map(|c| (&c.band, &c.handoff));
        let entries = next.map(|x| x.rows.clone()).unwrap_or_default();
        let rows_changed = entries != s.entries;
        if (moved || controls_changed || arrived) && (before_chat.is_some() || next_chat.is_some()) {
            window_trace(|| {
                let next_id = next.map(|x| x.id.as_str()).unwrap_or_default();
                let shown = sections.iter().find(|x| x.chat.as_ref().is_some_and(|c| c.shown));
                let shown = shown.map(|x| x.id.as_str()).unwrap_or_default();
                let buttons = |chat: Option<&crate::model::ChatSection<C>>| {
                    chat.into_iter().flat_map(|c| c.band.iter().map(|(label, _)| label.as_str())).collect::<Vec<_>>().join(" | ")
                };
                format!("chat view: previous={before} page={next_id} shown={shown} pending={:?} rows_changed={rows_changed} controls_changed={controls_changed} buttons={:?} -> {:?}", nav.pending, buttons(before_chat), buttons(next_chat))
            });
        }
        nav.sections = sections;
        nav.sync_attachment();
        s.dirty |= frame_moved || rows_changed || moved || controls_changed;
        if rows_changed || moved || controls_changed {
            let (old_scroll, old_full) = (s.scroll, s.size.1);
            let prepended = !moved && entries.len() > s.entries.len() && !s.entries.is_empty() && entries.last() == s.entries.last();
            s.entries = entries;
            relayout(s);
            s.hover = s.hover.filter(|&i| i < s.rows.len());
            let chat = s.nav.as_ref().is_some_and(|n| n.on_chat());
            s.scroll = if chat && moved {
                clamp_scroll(i32::MAX, s.size.1, s.view().1)
            } else if chat {
                chat_scroll(old_scroll, old_full, s.size.1, s.view().1, prepended)
            } else {
                clamp_scroll(s.scroll, s.size.1, s.view().1)
            };
        }
        return None;
    }
    let (entries, subtitle) = (s.refresh.as_ref()?)();
    s.subtitle = subtitle;
    if entries == s.entries {
        return None;
    }
    s.entries = entries;
    relayout(s);
    s.hover = s.hover.filter(|&i| i < s.rows.len());
    let view = s.view();
    s.scroll = clamp_scroll(s.scroll, s.size.1, view.1);
    let pos = s.position();
    Some((pos.0, pos.1, view.0, view.1))
}

/// A chat's page at its last line.
fn to_end<C: Act, S: Slide<Act = C>>(s: &mut State<C, S>) {
    if s.nav.as_ref().is_some_and(|n| n.on_chat()) {
        s.scroll = clamp_scroll(i32::MAX, s.size.1, s.view().1);
    }
}

/// The rows laid out anew. A row the pointer lit or a slider held that is no longer there is let go: the rows are the
/// one place that says which rows exist (a stale one aborted Daimo in the window procedure, 2026-11-29).
fn relayout<C: Act, S: Slide<Act = C>>(s: &mut State<C, S>) {
    if let Some(nav) = &mut s.nav {
        nav.sync_attachment();
    }
    lay_out(s);
    let n = s.rows.len();
    s.hover = s.hover.filter(|&i| i < n);
    s.drag = s.drag.filter(|&i| i < n);
}

fn lay_out<C: Act, S: Slide<Act = C>>(s: &mut State<C, S>) {
    if s.nav.is_some() {
        return relayout_page(s);
    }
    s.rows = flatten(&s.entries, &s.open, &s.metrics);
    // SAFETY: a device context that is released again; the font is ours
    let size = unsafe {
        let dc = GetDC(null_mut());
        let old = SelectObject(dc, s.font);
        let mut size = size(&s.rows, &s.metrics, &|t| text_width(dc, t));
        if let Some(at) = s.hint {
            let m = s.metrics;
            size.0 = match at {
                HintPlacement::Frame { width, .. } => width,
                _ => m.min_w.min(s.work.2 - s.work.0 - m.pad * 4).max(1),
            };
            let mut top = m.pad;
            for row in &mut s.rows {
                row.top = top;
                if let RowKind::Text { icon, doing, ref fold } = row.kind {
                    let gutter = (if icon.is_some() || row.depth > 0 { m.gutter } else { 0 }) + row.depth as i32 * m.gutter;
                    let mut bounds = rect(0, 0, (size.0 - m.pad * 4 - gutter).max(1), 0);
                    let label = wide(&row.label);
                    let lines = if doing || fold.is_some() { DT_SINGLELINE } else { DT_WORDBREAK };
                    DrawTextW(dc, label.as_ptr(), label.len() as i32 - 1, &mut bounds, DT_CALCRECT | lines | DT_NOPREFIX);
                    row.height = bounds.bottom + m.pad * 2;
                }
                match row.kind {
                    RowKind::Choice { .. } => row.height = m.row_h + m.pad,
                    RowKind::HintFooter { .. } => row.height = m.row_h + m.pad * 2,
                    // one thing: a thin strip for the cross; tabs: a line of them
                    RowKind::HintTabs { ref tabs, .. } => row.height = if tabs.is_empty() { 0 } else { m.row_h },
                    _ => {}
                }
                top += row.height;
            }
            size.1 = top + m.pad;
        }
        SelectObject(dc, old);
        ReleaseDC(null_mut(), dc);
        size
    };
    s.size = size;
}

/// The rows of the page of the settings window, measured with its font, and its height.
fn relayout_page<C: Act, S: Slide<Act = C>>(s: &mut State<C, S>) {
    let Some(nav) = &s.nav else { return };
    let width = nav.client.0 - nav.width;
    // SAFETY: a device context that is released again; the font is ours
    // the button beside the text field: the app of the chat on the page, as wide as its sign and words
    let app: Vec<(String, C)> = nav.sections.get(nav.chosen).and_then(|x| x.chat.as_ref()).map(|c| c.band.clone()).filter(|_| nav.band(&s.metrics) > 0).unwrap_or_default();
    let handoff: Option<(String, C)> = nav.sections.get(nav.chosen).and_then(|x| x.chat.as_ref()).and_then(|c| c.handoff.clone()).filter(|_| nav.band(&s.metrics) > 0);
    let (rows, spans, app_w, handoff_w) = unsafe {
        let dc = GetDC(null_mut());
        let old = SelectObject(dc, s.font);
        let m = s.metrics;
        let app_w: Vec<i32> = app.iter().map(|(words, _)| text_width(dc, words) + m.line2 + 5 * m.pad).collect();
        let handoff_w = handoff.as_ref().map_or(0, |(words, _)| text_width(dc, words) + m.line2 + 5 * m.pad);
        let wrap = |t: &str, w: i32| {
            let mut bounds = rect(0, 0, w.max(1), 0);
            let label = wide(t);
            DrawTextW(dc, label.as_ptr(), label.len() as i32 - 1, &mut bounds, DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX);
            bounds.bottom
        };
        let fold = Fold { open: &s.open, dropped: s.dropped.as_deref(), collapse_after: nav.collapse_after };
        let rows = page(&s.entries, &fold, width, &s.metrics, &nav.page, &|t| text_width(dc, t), &wrap);
        let labels: Vec<&str> = nav.tabs.iter().map(|t| t.label.as_str()).collect();
        let spans = if labels.len() > 1 { tab_spans(&labels, nav.tabs_left(&m), nav.page.inner, &|t| text_width(dc, t)) } else { Vec::new() };
        SelectObject(dc, old);
        ReleaseDC(null_mut(), dc);
        (rows, spans, app_w, handoff_w)
    };
    let bottom = rows.last().map_or(0, |r| r.top + r.height);
    s.rows = rows;
    s.size = (width, bottom + s.metrics.pad * 4);
    if let Some(nav) = s.nav.as_mut() {
        nav.tab_spans = spans;
        (nav.app, nav.app_w) = (app, app_w);
        (nav.handoff, nav.handoff_w) = (handoff, handoff_w);
    }
}

/// One frame of the motion: the highlight, the ring of the header, the fade. Frames come from a 16 ms timer.
fn tick<C: Act, S: Slide<Act = C>>(s: &mut State<C, S>) {
    let now = Instant::now();
    let dt = now.duration_since(s.last).as_secs_f32();
    s.last = now;
    let target = s.hover.and_then(|i| {
        let r = s.rows.get(i)?;
        (!matches!(r.kind, RowKind::Item { enabled: false, .. }) && (s.nav.is_none() || lights(&r.kind))).then_some((r.top, r.height))
    });
    s.glide.step(target, dt);
    if s.metrics.head_h > 0 && s.nav.is_none() {
        let st = (s.status)();
        let (key, _) = s.ring.step(st, dt);
        if s.key.as_ref() != Some(&key) {
            s.icon = composite(&crate::tray::draw_sized(&key, s.icon_px as u32), s.palette.bg);
            s.key = Some(key);
        }
        s.status_text = match &s.title {
            Some(t) => t(),
            None => status_line(&crate::tray::describe(&st, &s.locale), &s.locale),
        };
    }
    s.alpha = fade_alpha(now.duration_since(s.born).as_secs_f32() * 1000.0);
}

fn rect(l: i32, t: i32, r: i32, b: i32) -> RECT {
    RECT { left: l, top: t, right: r, bottom: b }
}

unsafe fn fill(dc: HDC, r: &RECT, color: u32) {
    let b = CreateSolidBrush(color);
    FillRect(dc, r, b);
    DeleteObject(b);
}

unsafe fn line(dc: HDC, color: u32, width: i32, pts: &[(i32, i32)]) {
    let pen = CreatePen(PS_SOLID, width, color);
    let old = SelectObject(dc, pen);
    MoveToEx(dc, pts[0].0, pts[0].1, null_mut());
    for p in &pts[1..] {
        LineTo(dc, p.0, p.1);
    }
    SelectObject(dc, old);
    DeleteObject(pen);
}

/// The ink of a sign: memory in its own colour, the rest in the accent.
fn ink_of(p: &crate::theme::Palette, icon: Icon) -> crate::theme::Rgb {
    match icon {
        Icon::Memory => p.memory,
        Icon::Check => p.place,
        _ => p.accent,
    }
}

/// How lit the dot `i` of three is at `t` seconds of a running action, 0 to 1: a light that goes over them in one
/// second, first to third, then again.
pub fn dot_light(t: f32, i: usize) -> f32 {
    let at = (t / DOT_PERIOD_S - i as f32 / 3.0).rem_euclid(1.0);
    (0.5 + 0.5 * (std::f32::consts::TAU * at).cos()).clamp(0.0, 1.0)
}

unsafe fn disc(dc: HDC, color: u32, cx: i32, cy: i32, r: i32) {
    let brush = CreateSolidBrush(color);
    let (ob, op) = (SelectObject(dc, brush), SelectObject(dc, GetStockObject(NULL_PEN)));
    Ellipse(dc, cx - r, cy - r, cx + r + 1, cy + r + 1);
    SelectObject(dc, ob);
    SelectObject(dc, op);
    DeleteObject(brush);
}

unsafe fn circle(dc: HDC, color: u32, width: i32, cx: i32, cy: i32, r: i32) {
    let pen = CreatePen(PS_SOLID, width, color);
    let (op, ob) = (SelectObject(dc, pen), SelectObject(dc, GetStockObject(NULL_BRUSH)));
    Ellipse(dc, cx - r, cy - r, cx + r + 1, cy + r + 1);
    SelectObject(dc, op);
    SelectObject(dc, ob);
    DeleteObject(pen);
}

/// The share of a timed note's time still left, 1 at its start and 0 at its end.
pub fn left_share(passed: std::time::Duration, total: std::time::Duration) -> f32 {
    if total.is_zero() {
        return 0.0;
    }
    (1.0 - passed.as_secs_f32() / total.as_secs_f32()).clamp(0.0, 1.0)
}

/// The points of the arc of a countdown ring around `(cx, cy)`: from the top, clockwise, `share` of the circle, in
/// `steps` pieces for the whole circle (none when nothing is left).
pub fn arc_points(cx: i32, cy: i32, r: i32, share: f32, steps: usize) -> Vec<(i32, i32)> {
    let n = (share * steps as f32).ceil() as usize;
    if n == 0 {
        return Vec::new();
    }
    (0..=n)
        .map(|i| {
            let a = std::f32::consts::TAU * share * i as f32 / n as f32;
            (cx + (r as f32 * a.sin()).round() as i32, cy - (r as f32 * a.cos()).round() as i32)
        })
        .collect()
}

/// The countdown ring of a timed note in its upper right corner: a dim circle and the accent arc of the time left.
unsafe fn paint_countdown(dc: HDC, w: i32, m: &Metrics, k: f32, p: &Palette, share: f32) {
    let r = (7.0 * k).round() as i32;
    let (cx, cy) = (w - m.pad - r - (2.0 * k) as i32, m.pad + r + (2.0 * k) as i32);
    let width = (2.0 * k).round().max(1.0) as i32;
    circle(dc, p.separator.colorref(), width, cx, cy, r);
    let arc = arc_points(cx, cy, r, share, 48);
    if arc.len() > 1 {
        line(dc, p.accent.colorref(), width, &arc);
    }
}

/// A bar with round ends from `l` to `r` around height `y`, `h` tall.
unsafe fn pill(dc: HDC, color: u32, l: i32, r: i32, y: i32, h: i32) {
    let brush = CreateSolidBrush(color);
    let (ob, op) = (SelectObject(dc, brush), SelectObject(dc, GetStockObject(NULL_PEN)));
    RoundRect(dc, l, y - h / 2, r.max(l + h) + 1, y + h - h / 2 + 1, h, h);
    SelectObject(dc, ob);
    SelectObject(dc, op);
    DeleteObject(brush);
}

/// The sign of an action, a Lucide icon (icons.rs) centred at `(cx, cy)` in `ink`, at the pixel size of the scale `k`:
/// drawn over what is under it with its own transparency. `size`: how much larger than the signs at the right end of a
/// row.
unsafe fn sign(dc: HDC, icon: Icon, cx: i32, cy: i32, k: f32, size: f32, ink: crate::theme::Rgb) {
    let px = (SIGN_PX as f32 * k * size).round().max(1.0) as i32;
    let rgba = crate::icons::cached(icon, px as u32, ink);
    let mut info: BITMAPINFO = std::mem::zeroed();
    info.bmiHeader = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: px,
        biHeight: -px,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        ..std::mem::zeroed()
    };
    let mut bits: *mut c_void = null_mut();
    let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if bmp.is_null() || bits.is_null() {
        return;
    }
    // GDI wants blue, green, red and the alpha, premultiplied as tiny-skia gives them
    let out = std::slice::from_raw_parts_mut(bits.cast::<u8>(), rgba.len());
    for (o, p) in out.chunks_exact_mut(4).zip(rgba.chunks_exact(4)) {
        o.copy_from_slice(&[p[2], p[1], p[0], p[3]]);
    }
    let mem = CreateCompatibleDC(dc);
    let old = SelectObject(mem, bmp);
    let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
    AlphaBlend(dc, cx - px / 2, cy - px / 2, px, px, mem, 0, 0, px, px, blend);
    SelectObject(mem, old);
    DeleteDC(mem);
    DeleteObject(bmp);
}

unsafe fn paint_hint_button(dc: HDC, label: &str, bounds: RECT, m: &Metrics, p: &Palette, hot: bool, primary: bool, centered: bool) {
    let base = if primary { crate::theme::Rgb::mix(p.bg, p.accent, 0.17) } else { crate::theme::Rgb::mix(p.bg, p.hover, 0.60) };
    let brush = CreateSolidBrush(if hot { p.hover } else { base }.colorref());
    let pen = CreatePen(PS_SOLID, 1, if hot || primary { p.accent } else { p.separator }.colorref());
    let (old_brush, old_pen) = (SelectObject(dc, brush), SelectObject(dc, pen));
    RoundRect(dc, bounds.left, bounds.top, bounds.right, bounds.bottom, m.pad, m.pad);
    SelectObject(dc, old_brush);
    SelectObject(dc, old_pen);
    DeleteObject(brush);
    DeleteObject(pen);
    let mut text = rect(bounds.left + m.pad, bounds.top, bounds.right - m.pad, bounds.bottom);
    let label = wide(label);
    SetTextColor(dc, if hot { p.hover_text } else { p.text }.colorref());
    let align = if centered { DT_CENTER } else { 0 };
    DrawTextW(dc, label.as_ptr(), label.len() as i32 - 1, &mut text, align | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
}

/// The whole window into `dc`.
unsafe fn paint<C: Act, S: Slide<Act = C>>(dc: HDC, s: &State<C, S>) {
    let (w, h) = s.size;
    let (m, k, p) = (&s.metrics, s.scale, &s.palette);
    fill(dc, &rect(0, 0, w, h), p.bg.colorref());
    SelectObject(dc, s.font);
    SetBkMode(dc, TRANSPARENT as i32);
    if m.head_h > 0 {
        let (x, y) = (m.pad * 2, m.pad + (m.head_h - s.icon_px) / 2);
        if !s.icon.is_empty() {
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: s.icon_px,
                biHeight: -s.icon_px,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };
            SetDIBitsToDevice(dc, x, y, s.icon_px as u32, s.icon_px as u32, 0, 0, 0, s.icon_px as u32, s.icon.as_ptr().cast(), &info, DIB_RGB_COLORS);
        }
        SetTextColor(dc, p.text.colorref());
        let gap = (12.0 * k) as i32;
        let (left, mid) = (x + s.icon_px + gap, m.pad + m.head_h / 2);
        let mut text = rect(left, m.pad, w - m.pad * 2, mid + (1.0 * k) as i32);
        let label = wide(&s.status_text);
        DrawTextW(dc, label.as_ptr(), label.len() as i32 - 1, &mut text, DT_SINGLELINE | DT_BOTTOM | DT_NOPREFIX | DT_END_ELLIPSIS);
        SetTextColor(dc, p.text_dim.colorref());
        let mut sub = rect(left, mid + (2.0 * k) as i32, w - m.pad * 2, m.pad + m.head_h);
        let label = wide(&s.subtitle);
        DrawTextW(dc, label.as_ptr(), label.len() as i32 - 1, &mut sub, DT_SINGLELINE | DT_TOP | DT_NOPREFIX | DT_END_ELLIPSIS);
        let y = m.pad + m.head_h - 1;
        line(dc, p.separator.colorref(), 1, &[(m.pad * 2, y), (w - m.pad * 2, y)]);
    }
    if s.hint.is_none() && s.glide.shown > 0.01 {
        let (top, bottom) = (s.glide.top.round() as i32, (s.glide.top + s.glide.height).round() as i32);
        let lit = crate::theme::Rgb::mix(p.bg, p.hover, s.glide.shown);
        let brush = CreateSolidBrush(lit.colorref());
        let (ob, op) = (SelectObject(dc, brush), SelectObject(dc, GetStockObject(NULL_PEN)));
        let r = (6.0 * k) as i32;
        RoundRect(dc, m.pad, top, w - m.pad + 1, bottom + 1, r, r);
        SelectObject(dc, ob);
        SelectObject(dc, op);
        DeleteObject(brush);
        let bar = (3.0 * k).round() as i32;
        let inset = (7.0 * k) as i32;
        let accent = crate::theme::Rgb::mix(lit, p.accent, s.glide.shown);
        fill(dc, &rect(m.pad, top + inset, m.pad + bar, bottom - inset), accent.colorref());
    }
    for (i, row) in s.rows.iter().enumerate() {
        let (top, bottom) = (row.top, row.top + row.height);
        match &row.kind {
            RowKind::Choice { .. } => {
                paint_hint_button(dc, &row.label, rect(m.pad, top, w - m.pad, top + m.row_h),
                    m, p, s.hover == Some(i), false, false);
                continue;
            }
            RowKind::HintTabs { tabs, .. } => {
                let (spans, cross) = head_spans(w, m.pad, tabs.len(), m.line2);
                for ((left, right), (label, now, _)) in spans.iter().zip(tabs) {
                    SetTextColor(dc, if *now { p.text } else { p.text_dim }.colorref());
                    let t = wide(label);
                    let mut at = rect(*left, top, *right, bottom - 2);
                    DrawTextW(dc, t.as_ptr(), t.len() as i32 - 1, &mut at, DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
                    if *now {
                        fill(dc, &rect(*left + m.pad, bottom - 3, *right - m.pad, bottom - 1), p.accent.colorref());
                    }
                }
                if !tabs.is_empty() {
                    line(dc, p.separator.colorref(), 1, &[(m.pad, bottom - 1), (w - m.pad, bottom - 1)]);
                }
                // the cross: two thin strokes, brighter under the pointer; alone, in the corner over the first line
                let hot = s.hover == Some(i);
                let cy = if tabs.is_empty() { top + m.line2 / 2 } else { (top + bottom) / 2 };
                let (cx, half) = ((cross.0 + cross.1) / 2, m.line2 / 5);
                let ink = if hot { p.text } else { p.text_dim };
                line(dc, ink.colorref(), 1, &[(cx - half, cy - half), (cx + half + 1, cy + half + 1)]);
                line(dc, ink.colorref(), 1, &[(cx - half, cy + half), (cx + half + 1, cy - half - 1)]);
                continue;
            }
            RowKind::HintFooter { secondary, primary } => {
                line(dc, p.separator.colorref(), 1, &[(m.pad, top), (w - m.pad, top)]);
                for ((left, right), (label, is_primary)) in footer_spans(w, m.pad).into_iter()
                    .zip([(&secondary.0, false), (&primary.0, true)]) {
                    paint_hint_button(dc, label, rect(left, top + m.pad, right, top + m.pad + m.row_h),
                        m, p, s.footer_hover == Some(is_primary), is_primary, true);
                }
                continue;
            }
            _ => {}
        }
        if matches!(row.kind, RowKind::Separator) {
            let y = top + row.height / 2;
            line(dc, p.separator.colorref(), 1, &[(m.pad * 2, y), (w - m.pad * 2, y)]);
            continue;
        }
        let enabled = !matches!(row.kind, RowKind::Item { enabled: false, action: None, .. });
        let hot = s.hover == Some(i) && enabled;
        let ink = if !enabled { p.text_dim } else if hot { p.hover_text } else { p.text };
        SetTextColor(dc, ink.colorref());
        let left = m.pad + m.gutter + m.indent * row.depth as i32;
        // a slider's name takes the line of an item, its track the band below
        let line_bottom = match row.kind {
            RowKind::Slider { .. } | RowKind::Progress { .. } => top + m.row_h,
            // a field's value sits on its lower line, under its name
            RowKind::Field { .. } => bottom - (2.0 * k) as i32,
            _ => bottom,
        };
        let text_top = if matches!(row.kind, RowKind::Field { .. }) { top + m.line2 - (2.0 * k) as i32 } else { top };
        let mut text = rect(left, text_top, w - m.pad - m.arrow, line_bottom);
        if let RowKind::Stage { phase, .. } = &row.kind {
            SetTextColor(dc, if *phase == Phase::Now { p.text } else { p.text_dim }.colorref());
        }
        let label = wide(&row.label);
        if let RowKind::Text { icon, doing, fold } = &row.kind {
            let (icon, doing) = (*icon, *doing);
            if icon == Some(Icon::Memory) {
                // a card of memory is tinted with its colour, so a write is seen at once
                fill(dc, &rect(m.pad, top, w - m.pad, bottom), crate::theme::Rgb::mix(p.bg, p.memory, 0.16).colorref());
            }
            // a step of a series stands under the words of its line, in a column of its own signs
            let ind = row.depth as i32 * m.gutter;
            let gutter = ind + if let Some(icon) = icon {
                sign(dc, icon, m.pad * 2 + ind + m.gutter / 3, (top + bottom) / 2, k, if row.depth > 0 { 1.0 } else { 1.35 }, ink_of(p, icon));
                m.gutter
            } else if row.depth > 0 { m.gutter } else { 0 };
            if doing || fold.is_some() {
                // one line, the dots after its words; the light runs over them while the action goes on
                let r = (1.0 * k).round().max(1.0) as i32;
                let step = if doing { (3.5 * k).round() as i32 } else { 0 };
                let room = 3 * step + m.pad + if fold.is_some() { m.arrow } else { 0 };
                // the words as wide as they are, never past the room left for the dots: a long line loses its end
                let most = (w - m.pad * 4 - gutter - room).max(1);
                let mut size = rect(0, 0, most, 0);
                DrawTextW(dc, label.as_ptr(), label.len() as i32 - 1, &mut size, DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX);
                let mut body = rect(m.pad * 2 + gutter, top, m.pad * 2 + gutter + size.right.min(most), bottom);
                // the start of a command is what tells it; a path comes already as its file name
                DrawTextW(dc, label.as_ptr(), label.len() as i32 - 1, &mut body, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | if doing { 0 } else { DT_END_ELLIPSIS });
                let t = s.born.elapsed().as_secs_f32();
                for d in (0..3).filter(|_| doing) {
                    let c = crate::theme::Rgb::mix(p.text_dim, p.accent, dot_light(t, d));
                    // on the base line of the words: half their height below the middle, less the part under it
                    let base = (top + bottom) / 2 + size.bottom / 2 - size.bottom / 4 + r;
                    disc(dc, c.colorref(), body.right + r * 2 + step / 2 + d as i32 * step, base, r);
                }
                // the chevron of its context: right when folded, down when open
                if let Some((_, open)) = fold {
                    let (x, mid, q) = (w - m.pad * 2 - m.arrow / 2, (top + bottom) / 2, (4.0 * k).round() as i32);
                    let pts = if *open {
                        [(x - q, mid - q / 2), (x, mid + q / 2), (x + q, mid - q / 2)]
                    } else {
                        [(x - q / 2, mid - q), (x + q / 2, mid), (x - q / 2, mid + q)]
                    };
                    line(dc, p.text_dim.colorref(), (1.6 * k).round().max(1.0) as i32, &pts);
                }
                continue;
            }
            let mut body = rect(m.pad * 2 + gutter, top + m.pad, w - m.pad * 2, bottom);
            DrawTextW(dc, label.as_ptr(), label.len() as i32 - 1, &mut body, DT_WORDBREAK | DT_NOPREFIX);
            continue;
        }
        let cut = if matches!(row.kind, RowKind::Field { .. }) { DT_PATH_ELLIPSIS } else { DT_END_ELLIPSIS };
        DrawTextW(dc, label.as_ptr(), label.len() as i32 - 1, &mut text, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | cut);
        if let RowKind::Item { action: Some((words, c)), .. } = &row.kind {
            let x = if c.leads() { m.pad + (m.indent * row.depth as i32) + (m.gutter as f32 * 0.42) as i32 } else { w - m.pad - m.arrow / 2 };
            sign(dc, c.icon(), x, (top + line_bottom) / 2, k, 1.0, p.accent);
            // what the action is, grey beside its icon: «(не установлен)», «Войти»
            if !words.is_empty() {
                SelectObject(dc, s.small);
                SetTextColor(dc, p.text_dim.colorref());
                let t = wide(words);
                let mut at = rect(left, top, w - m.pad - m.arrow, line_bottom);
                DrawTextW(dc, t.as_ptr(), t.len() as i32 - 1, &mut at, DT_SINGLELINE | DT_VCENTER | DT_RIGHT | DT_NOPREFIX);
                SelectObject(dc, s.font);
            }
        }
        let mid = (top + bottom) / 2;
        let step = (4.0 * k).round() as i32;
        match &row.kind {
            RowKind::Item { checked: Some(true), action, .. } if !action.as_ref().is_some_and(|(_, c)| c.leads()) => {
                let x = m.pad + (m.indent * row.depth as i32) + (m.gutter as f32 * 0.42) as i32;
                line(dc, p.accent.colorref(), (2.0 * k).round() as i32, &[(x - step, mid), (x - step / 3, mid + step), (x + step, mid - step)]);
            }
            RowKind::Sub { open, icon, .. } => {
                if let Some(icon) = icon {
                    let cx = m.pad + (m.indent * row.depth as i32) + (m.gutter as f32 * 0.42) as i32;
                    sign(dc, *icon, cx, mid, k, 1.35, p.accent);
                }
                let x = w - m.pad - m.arrow / 2;
                let pts = if *open {
                    [(x - step, mid - step / 2), (x, mid + step / 2), (x + step, mid - step / 2)]
                } else {
                    [(x - step / 2, mid - step), (x + step / 2, mid), (x - step / 2, mid + step)]
                };
                line(dc, p.text_dim.colorref(), (1.5 * k).round().max(1.0) as i32, &pts);
            }
            RowKind::Note { icon } => {
                let cx = m.pad + (m.indent * row.depth as i32) + (m.gutter as f32 * 0.42) as i32;
                sign(dc, *icon, cx, mid, k, 1.35, p.accent); // a little larger: it leads its line
            }
            RowKind::Field { label, .. } => {
                SelectObject(dc, s.small);
                SetTextColor(dc, p.text_dim.colorref());
                let mut name = rect(left, top + (4.0 * k) as i32, w - m.pad - m.arrow, top + (4.0 * k) as i32 + m.line2);
                let t = wide(label);
                DrawTextW(dc, t.as_ptr(), t.len() as i32 - 1, &mut name, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
                SelectObject(dc, s.font);
                let ink = if hot { p.accent } else { crate::theme::Rgb::mix(p.text_dim, p.accent, 0.6) };
                sign(dc, Icon::Pencil, w - m.pad - m.arrow / 2, (text_top + line_bottom) / 2, k, 1.0, ink);
            }
            RowKind::Progress { figure, permille, note, moving } => {
                // the figure at the end of the name's line, in the accent
                SetTextColor(dc, p.accent.colorref());
                let t = wide(figure);
                let mut at = text;
                DrawTextW(dc, t.as_ptr(), t.len() as i32 - 1, &mut at, DT_SINGLELINE | DT_VCENTER | DT_RIGHT | DT_NOPREFIX);
                // the bar: a groove, the part done in the accent, and a glint running along the part done
                let span = (left, w - m.pad - m.arrow);
                let (y, h) = (top + m.row_h + m.slide_h / 2 - (3.0 * k) as i32, (6.0 * k).round() as i32);
                pill(dc, p.separator.colorref(), span.0, span.1, y, h);
                let done = span.0 + ((span.1 - span.0) as f32 * *permille as f32 / 1000.0).round() as i32;
                if *permille > 0 {
                    pill(dc, p.accent.colorref(), span.0, done, y, h);
                    let run = done - span.0;
                    if *moving && run > 4 * h {
                        let glint = (40.0 * k) as i32;
                        let t = (s.born.elapsed().as_secs_f32() / 1.8).fract();
                        let gx = span.0 - glint + ((run + glint) as f32 * t) as i32;
                        let light = crate::theme::Rgb::mix(p.accent, crate::theme::Rgb(255, 255, 255), 0.35);
                        let (l, r) = (gx.max(span.0 + h / 2), (gx + glint).min(done - h / 2));
                        if r > l {
                            fill(dc, &rect(l, y - h / 2 + (1.0 * k) as i32, r, y + h - h / 2 - (1.0 * k) as i32), light.colorref());
                        }
                    }
                }
                SelectObject(dc, s.small);
                SetTextColor(dc, p.text_dim.colorref());
                let mut under = rect(left, top + m.row_h + m.slide_h - (2.0 * k) as i32, span.1, bottom);
                let t = wide(note);
                DrawTextW(dc, t.as_ptr(), t.len() as i32 - 1, &mut under, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
                SelectObject(dc, s.font);
            }
            RowKind::Stage { phase, note } => {
                // the sign in the column of the checks; stages one after another are joined as a path
                let cx = m.pad + (m.indent * row.depth as i32) + (m.gutter as f32 * 0.42) as i32;
                let rr = (5.5 * k).round() as i32;
                let thin = (1.6 * k).round().max(1.0) as i32;
                let path = |ph: Phase| if ph == Phase::Done { p.accent } else { p.separator };
                let joined = |j: usize| s.rows.get(j).and_then(|r| match r.kind { RowKind::Stage { phase, .. } => Some(phase), _ => None });
                if let Some(before) = i.checked_sub(1).and_then(joined) {
                    line(dc, path(before).colorref(), thin, &[(cx, top), (cx, mid - rr - (2.0 * k) as i32)]);
                }
                if joined(i + 1).is_some() {
                    line(dc, path(*phase).colorref(), thin, &[(cx, mid + rr + (2.0 * k) as i32), (cx, bottom)]);
                }
                match phase {
                    Phase::Done => {
                        disc(dc, p.accent.colorref(), cx, mid, rr);
                        let q = (2.5 * k).round() as i32;
                        line(dc, p.bg.colorref(), (1.8 * k).round().max(1.0) as i32, &[(cx - q, mid), (cx - q / 3, mid + q), (cx + q + 1, mid - q)]);
                    }
                    Phase::Now => {
                        circle(dc, p.accent.colorref(), thin, cx, mid, rr);
                        // the dot breathes while the stage goes on
                        let t = pulse(s.born);
                        disc(dc, p.accent.colorref(), cx, mid, ((1.8 + 1.4 * t) * k).round() as i32);
                    }
                    Phase::Later => circle(dc, p.separator.colorref(), thin, cx, mid, rr),
                }
                if !note.is_empty() {
                    SelectObject(dc, s.small);
                    SetTextColor(dc, p.text_dim.colorref());
                    let t = wide(note);
                    let mut at = rect(left, top, w - m.pad - m.arrow / 2, bottom);
                    DrawTextW(dc, t.as_ptr(), t.len() as i32 - 1, &mut at, DT_SINGLELINE | DT_VCENTER | DT_RIGHT | DT_NOPREFIX);
                    SelectObject(dc, s.font);
                }
            }
            RowKind::Slider { value, min, max, slide, .. } => {
                // the value at the end of the name's line, the track under both: the part up to the knob in accent
                SetTextColor(dc, if hot { p.hover_text } else { p.text_dim }.colorref());
                let shown = wide(&slide.text(*value));
                let mut at = text;
                DrawTextW(dc, shown.as_ptr(), shown.len() as i32 - 1, &mut at, DT_SINGLELINE | DT_VCENTER | DT_RIGHT | DT_NOPREFIX);
                let span = track(row, w, m);
                let y = top + m.row_h + m.slide_h / 2 - (2.0 * k) as i32;
                let knob = x_at(*value, span, *min, *max);
                let thin = (2.0 * k).round().max(1.0) as i32;
                line(dc, p.separator.colorref(), thin, &[(span.0, y), (span.1, y)]);
                line(dc, p.accent.colorref(), (3.0 * k).round() as i32, &[(span.0, y), (knob, y)]);
                let r = (6.0 * k).round() as i32;
                let brush = CreateSolidBrush(p.accent.colorref());
                let (ob, op) = (SelectObject(dc, brush), SelectObject(dc, GetStockObject(NULL_PEN)));
                Ellipse(dc, knob - r, y - r, knob + r + 1, y + r + 1);
                SelectObject(dc, ob);
                SelectObject(dc, op);
                DeleteObject(brush);
            }
            _ => {}
        }
    }
    // a note with a time: its ring empties as the time runs out (any timed hint, one path)
    if let Some((from, total)) = s.timed {
        paint_countdown(dc, w, m, k, p, left_share(s.clock.time.saturating_duration_since(from), total));
    }
    if s.nav.is_none() {
        let edge = CreateSolidBrush(p.border.colorref());
        FrameRect(dc, &rect(0, 0, w, h), edge);
        DeleteObject(edge);
    }
}

/// A button of the page: its words, or its sign when it has none, in a rounded frame lit under the pointer.
unsafe fn page_button<C: Act, S: Slide<Act = C>>(dc: HDC, s: &State<C, S>, words: &str, icon: Icon, r: RECT, hot: bool) {
    let (k, p) = (s.scale, &s.palette);
    let brush = CreateSolidBrush(if hot { p.hover } else { crate::theme::Rgb::mix(p.bg, p.hover, 0.5) }.colorref());
    let pen = CreatePen(PS_SOLID, 1, if hot { p.accent } else { p.separator }.colorref());
    let (ob, op) = (SelectObject(dc, brush), SelectObject(dc, pen));
    let radius = (8.0 * k) as i32;
    RoundRect(dc, r.left, r.top, r.right, r.bottom, radius, radius);
    SelectObject(dc, ob);
    SelectObject(dc, op);
    DeleteObject(brush);
    DeleteObject(pen);
    if words.is_empty() {
        sign(dc, icon, (r.left + r.right) / 2, (r.top + r.bottom) / 2, k, 1.0, p.accent);
    } else {
        SetTextColor(dc, if hot { p.hover_text } else { p.text }.colorref());
        let t = wide(words);
        let mut at = r;
        DrawTextW(dc, t.as_ptr(), t.len() as i32 - 1, &mut at, DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
    }
}

/// A rounded box from `l` to `r` around height `mid`: the frame of segments and of a list that drops down.
unsafe fn page_box(dc: HDC, fill_with: u32, edge: u32, l: i32, r: i32, mid: i32, h: i32, radius: i32) {
    let brush = CreateSolidBrush(fill_with);
    let pen = CreatePen(PS_SOLID, 1, edge);
    let (ob, op) = (SelectObject(dc, brush), SelectObject(dc, pen));
    RoundRect(dc, l, mid - h / 2, r, mid + h - h / 2, radius, radius);
    SelectObject(dc, ob);
    SelectObject(dc, op);
    DeleteObject(brush);
    DeleteObject(pen);
}

/// The page of the settings window into `dc`, its whole height: the name of the section, then each row with its name,
/// its grey line and its control, thin lines between the rows, a header over each group.
fn pulse(born: Instant) -> f32 {
    (born.elapsed().as_secs_f32() * std::f32::consts::TAU / 1.4).sin() * 0.5 + 0.5
}

unsafe fn paint_page<C: Act, S: Slide<Act = C>>(dc: HDC, s: &State<C, S>, nav: &Nav<C, S>, span: (i32, i32)) {
    let (m, k, p, pg) = (&s.metrics, s.scale, &s.palette, &nav.page);
    let w = s.size.0;
    let right = w - pg.margin;
    SetBkMode(dc, TRANSPARENT as i32);
    if nav.tab_spans.is_empty() {
        let label = wide(nav.sections.get(nav.chosen).map_or("", |x| x.label.as_str()));
        SelectObject(dc, nav.title_font);
        SetTextColor(dc, p.text.colorref());
        let mut head = rect(pg.margin, m.pad, right, m.pad + m.head_h);
        DrawTextW(dc, label.as_ptr(), label.len() as i32 - 1, &mut head, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
        SelectObject(dc, s.font);
    } else {
        // the bar of tabs: the chosen one in the ink of the text over an accent line, the others dim
        let y = m.pad + m.head_h - (3.0 * k).round() as i32;
        for (i, (tab, span)) in nav.tabs.iter().zip(&nav.tab_spans).enumerate() {
            let on = i == nav.tab;
            SelectObject(dc, if on { nav.group_font } else { s.font });
            SetTextColor(dc, if on { p.text } else { p.text_dim }.colorref());
            let t = wide(&tab.label);
            let mut at = rect(span.0, m.pad, span.1, m.pad + m.head_h);
            DrawTextW(dc, t.as_ptr(), t.len() as i32 - 1, &mut at, DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
            if on {
                fill(dc, &rect(span.0 + pg.inner / 2, y, span.1 - pg.inner / 2, y + (2.0 * k).round().max(1.0) as i32), p.accent.colorref());
            }
        }
        SelectObject(dc, s.font);
        line(dc, p.separator.colorref(), 1, &[(pg.margin, m.pad + m.head_h), (right, m.pad + m.head_h)]);
    }
    if s.glide.shown > 0.01 {
        let (top, bottom) = (s.glide.top.round() as i32, (s.glide.top + s.glide.height).round() as i32);
        let lit = crate::theme::Rgb::mix(p.bg, p.hover, s.glide.shown * 0.7);
        let brush = CreateSolidBrush(lit.colorref());
        let (ob, op) = (SelectObject(dc, brush), SelectObject(dc, GetStockObject(NULL_PEN)));
        let r = (8.0 * k) as i32;
        RoundRect(dc, pg.margin - m.pad * 2, top, right + m.pad * 2 + 1, bottom, r, r);
        SelectObject(dc, ob);
        SelectObject(dc, op);
        DeleteObject(brush);
    }
    let thin = (1.5 * k).round().max(1.0) as i32;
    let step = (4.0 * k).round() as i32;
    let chevron = |x: i32, mid: i32, open: bool, ink: u32| {
        let pts = if open {
            [(x - step, mid + step / 2), (x, mid - step / 2), (x + step, mid + step / 2)]
        } else {
            [(x - step, mid - step / 2), (x, mid + step / 2), (x + step, mid - step / 2)]
        };
        line(dc, ink, thin, &pts);
    };
    for (i, row) in s.rows.iter().enumerate() {
        if !shows(row.top, row.height, span.0, span.1) {
            continue;
        }
        let (top, bottom) = (row.top, row.top + row.height);
        let mid = (top + bottom) / 2;
        let left = pg.margin + m.indent * row.depth as i32;
        let hot = s.hover == Some(i);
        let pointed = s.hover == Some(i) && (row.aside.0..row.aside.1).contains(&s.pointer);
        let header = |r: Option<&Row<C, S>>| matches!(r.map(|r| &r.kind), Some(RowKind::Header { .. }) | None);
        // a chat and the cards of the commands stand apart by their own boxes: no lines between them
        let boxed = |r: Option<&Row<C, S>>| matches!(r.map(|r| &r.kind), Some(RowKind::Chips { .. } | RowKind::Bubble | RowKind::Reply { .. } | RowKind::Card { .. } | RowKind::Command(_) | RowKind::Line { .. } | RowKind::More { .. }));
        if !header(Some(row)) && !header(s.rows.get(i + 1)) && !boxed(Some(row)) && !boxed(s.rows.get(i + 1)) {
            line(dc, p.separator.colorref(), 1, &[(left, bottom - 1), (right, bottom - 1)]);
        }
        match &row.kind {
            RowKind::Header { open, .. } => {
                SelectObject(dc, nav.group_font);
                SetTextColor(dc, if row.depth == 0 { p.text } else { p.text_dim }.colorref());
                let t = wide(&row.label);
                let mut at = rect(left, top + m.pad, right - m.arrow, bottom);
                DrawTextW(dc, t.as_ptr(), t.len() as i32 - 1, &mut at, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
                SelectObject(dc, s.font);
                if let Some(open) = open {
                    chevron(right - m.arrow / 2, (top + m.pad + bottom) / 2, *open, if hot { p.accent } else { p.text_dim }.colorref());
                }
            }
            RowKind::Setting { about, control, tint } => {
                if *tint {
                    fill(dc, &rect(left - m.pad, top + 1, row.aside.1.max(left) + m.pad, top + row.height - 1), crate::theme::Rgb::mix(p.bg, p.memory, 0.16).colorref());
                }
                let enabled = !matches!(control, Drawn::Plain { enabled: false, action: None, .. });
                let title_h = m.row_h * 2 / 3;
                let block = if about.is_empty() { title_h } else { title_h + m.line2 };
                let y0 = top + (row.height - block) / 2;
                let text_right = (row.aside.0 - pg.inner).max(left + m.indent);
                SetTextColor(dc, if enabled { p.text } else { p.text_dim }.colorref());
                let t = wide(&row.label);
                let mut at = rect(left, y0, text_right, y0 + title_h);
                DrawTextW(dc, t.as_ptr(), t.len() as i32 - 1, &mut at, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
                if !about.is_empty() {
                    SelectObject(dc, s.small);
                    SetTextColor(dc, p.text_dim.colorref());
                    let t = wide(about);
                    let mut at = rect(left, y0 + title_h, text_right, y0 + title_h + m.line2);
                    DrawTextW(dc, t.as_ptr(), t.len() as i32 - 1, &mut at, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
                    SelectObject(dc, s.font);
                }
                let tall = m.row_h * 3 / 4;
                let radius = (8.0 * k) as i32;
                match control {
                    Drawn::Plain { action: Some((words, c)), .. } => {
                        page_button(dc, s, words, c.icon(), rect(row.aside.0, mid - tall / 2, row.aside.1, mid + tall - tall / 2), pointed);
                    }
                    Drawn::Plain { .. } => {}
                    Drawn::Switch { on, buttons, .. } => {
                        for b in buttons {
                            let c = b.command.as_ref();
                            page_button(dc, s, &b.label, c.map_or(crate::model::Icon::Plus, Act::icon), rect(b.span.0, mid - tall / 2, b.span.1, mid + tall - tall / 2), pointed);
                        }
                        let (sw, sh) = pg.switch;
                        let x0 = row.aside.1 - sw;
                        let track = if *on { p.accent } else { crate::theme::Rgb::mix(p.separator, p.text_dim, if hot { 0.6 } else { 0.35 }) };
                        pill(dc, track.colorref(), x0, x0 + sw, mid, sh);
                        let r = sh / 2 - (3.0 * k).round() as i32;
                        let cx = if *on { x0 + sw - sh / 2 } else { x0 + sh / 2 };
                        disc(dc, if *on { p.bg } else { p.text }.colorref(), cx, mid, r);
                    }
                    Drawn::Segments(parts) => {
                        page_box(dc, crate::theme::Rgb::mix(p.bg, p.hover, 0.35).colorref(), p.separator.colorref(), row.aside.0, row.aside.1, mid, tall, radius);
                        let inset = (3.0 * k).round() as i32;
                        for part in parts {
                            let under = hot && (part.span.0..part.span.1).contains(&s.pointer) && part.command.is_some();
                            if part.on || under {
                                let lit = if part.on { crate::theme::Rgb::mix(p.bg, p.accent, 0.28) } else { p.hover };
                                page_box(dc, lit.colorref(), lit.colorref(), part.span.0 + inset, part.span.1 - inset, mid, tall - 2 * inset, radius);
                            }
                            SetTextColor(dc, if part.on || under { p.text } else { p.text_dim }.colorref());
                            let t = wide(&part.label);
                            let mut at = rect(part.span.0, mid - tall / 2, part.span.1, mid + tall - tall / 2);
                            DrawTextW(dc, t.as_ptr(), t.len() as i32 - 1, &mut at, DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
                        }
                    }
                    Drawn::Dropdown { now, open, buttons, .. } => {
                        for b in buttons {
                            let c = b.command.as_ref();
                            let under = hot && (b.span.0..b.span.1).contains(&s.pointer);
                            page_button(dc, s, &b.label, c.map_or(crate::model::Icon::Plus, Act::icon), rect(b.span.0, mid - tall / 2, b.span.1, mid + tall - tall / 2), under);
                        }
                        // the list starts `inner` right of its last button
                        let list = buttons.last().map_or(row.aside.0, |b| b.span.1 + pg.inner);
                        let edge = if *open || hot { p.accent } else { p.separator };
                        page_box(dc, crate::theme::Rgb::mix(p.bg, p.hover, 0.35).colorref(), edge.colorref(), list, row.aside.1, mid, tall, radius);
                        SetTextColor(dc, p.text.colorref());
                        let t = wide(now);
                        let mut at = rect(list + pg.inner, mid - tall / 2, row.aside.1 - m.arrow, mid + tall - tall / 2);
                        DrawTextW(dc, t.as_ptr(), t.len() as i32 - 1, &mut at, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
                        chevron(row.aside.1 - m.arrow / 2 - pg.inner / 3, mid, *open, p.text_dim.colorref());
                    }
                    Drawn::Slider { value, min, max, slide, .. } => {
                        let span = row.aside;
                        let knob = x_at(*value, span, *min, *max);
                        line(dc, p.separator.colorref(), (2.0 * k).round().max(1.0) as i32, &[(span.0, mid), (span.1, mid)]);
                        line(dc, p.accent.colorref(), (3.0 * k).round() as i32, &[(span.0, mid), (knob, mid)]);
                        disc(dc, p.accent.colorref(), knob, mid, (7.0 * k).round() as i32);
                        SetTextColor(dc, if hot { p.text } else { p.text_dim }.colorref());
                        let t = wide(&slide.text(*value));
                        let mut at = rect(span.1 + m.pad, top, right, bottom);
                        DrawTextW(dc, t.as_ptr(), t.len() as i32 - 1, &mut at, DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
                    }
                    Drawn::Field { value, .. } => {
                        SetTextColor(dc, p.text_dim.colorref());
                        let t = wide(value);
                        let mut at = rect(row.aside.0, top, row.aside.1 - m.arrow, bottom);
                        DrawTextW(dc, t.as_ptr(), t.len() as i32 - 1, &mut at, DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_PATH_ELLIPSIS);
                        let ink = if hot { p.accent } else { crate::theme::Rgb::mix(p.text_dim, p.accent, 0.6) };
                        sign(dc, Icon::Pencil, row.aside.1 - m.arrow / 2, mid, k, 1.0, ink);
                    }
                }
            }
            RowKind::Item { checked, enabled, action, .. } => {
                let dim = !*enabled && action.is_none();
                if *checked == Some(true) {
                    let x = left + (m.gutter as f32 * 0.42) as i32;
                    line(dc, p.accent.colorref(), (2.0 * k).round() as i32, &[(x - step, mid), (x - step / 3, mid + step), (x + step, mid - step)]);
                }
                let text_left = if checked.is_some() { left + m.gutter } else { left };
                SetTextColor(dc, if dim { p.text_dim } else { p.text }.colorref());
                let t = wide(&row.label);
                let mut at = rect(text_left, top, (row.aside.0 - pg.inner).max(text_left + m.indent), bottom);
                DrawTextW(dc, t.as_ptr(), t.len() as i32 - 1, &mut at, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
                if let Some((words, c)) = action {
                    let tall = m.row_h * 3 / 4;
                    page_button(dc, s, words, c.icon(), rect(row.aside.0, mid - tall / 2, row.aside.1, mid + tall - tall / 2), pointed);
                }
            }
            RowKind::Text { icon, .. } => {
                // a phrase of the chat leads with its sign (the person, Daimo); a note of the settings is dim
                let text_left = match icon {
                    Some(icon) => {
                        sign(dc, *icon, left + m.gutter / 3, top + m.pad + m.row_h / 3, k, 1.15, ink_of(p, *icon));
                        left + m.gutter
                    }
                    None => left,
                };
                SetTextColor(dc, if icon.is_some() { p.text } else { p.text_dim }.colorref());
                let t = wide(&row.label);
                let mut at = rect(text_left, top + m.pad, right, bottom);
                DrawTextW(dc, t.as_ptr(), t.len() as i32 - 1, &mut at, DT_WORDBREAK | DT_NOPREFIX);
            }
            RowKind::Chips { chips } => {
                // small muted pills: a sign, the words, and a chevron on one that folds its whole text
                SelectObject(dc, s.small);
                let h = m.line2 + m.pad;
                for c in chips {
                    let (l, r) = c.span;
                    let under = hot && (l..r).contains(&s.pointer) && c.path.is_some();
                    let ground = crate::theme::Rgb::mix(p.bg, p.hover, if under { 1.0 } else { 0.55 });
                    page_box(dc, ground.colorref(), p.separator.colorref(), l, r, mid, h, h);
                    let cx = l + pg.inner / 2 + m.line2 / 2;
                    sign(dc, c.icon, cx, mid, k, 0.8, p.text_dim);
                    let end = if c.path.is_some() { r - m.arrow / 2 } else { r - pg.inner / 2 };
                    SetTextColor(dc, if under { p.text } else { p.text_dim }.colorref());
                    let t = wide(&c.label);
                    let mut at = rect(cx + m.line2 / 2 + m.pad / 2, top, end, bottom);
                    DrawTextW(dc, t.as_ptr(), t.len() as i32 - 1, &mut at, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
                    if c.path.is_some() {
                        chevron(r - pg.inner / 2 - step, mid, c.open, p.text_dim.colorref());
                    }
                }
                SelectObject(dc, s.font);
            }
            RowKind::Bubble => {
                // the person's words: the main bubble, at the right, tinted with the accent
                let (l, r) = row.aside;
                let tint = crate::theme::Rgb::mix(p.bg, p.accent, 0.16);
                page_box(dc, tint.colorref(), crate::theme::Rgb::mix(p.bg, p.accent, 0.32).colorref(), l, r, mid, row.height - 2 * m.pad, (14.0 * k) as i32);
                SetTextColor(dc, p.text.colorref());
                let t = wide(&row.label);
                let mut at = rect(l + pg.inner, top + 2 * m.pad, r - pg.inner, bottom - m.pad);
                DrawTextW(dc, t.as_ptr(), t.len() as i32 - 1, &mut at, DT_WORDBREAK | DT_NOPREFIX);
            }
            RowKind::Reply { lead } => {
                if *lead {
                    sign(dc, Icon::Brain, left + m.gutter / 3, top + m.pad + m.row_h / 3, k, 1.15, p.accent);
                }
                SetTextColor(dc, p.text.colorref());
                let t = wide(&row.label);
                let mut at = rect(left + m.gutter, top + m.pad, right, bottom);
                DrawTextW(dc, t.as_ptr(), t.len() as i32 - 1, &mut at, DT_WORDBREAK | DT_NOPREFIX);
            }
            RowKind::Card { icon, group, result, pending, command, fold } => {
                // a marker inside a reply: a box tinted by its group, a bar and a sign in its colour, its label, its
                // result grey at the right end
                let ink = group_ink(p, *group);
                let (l, r) = row.aside;
                let lit = hot && (command.is_some() || fold.is_some());
                let h = m.row_h;
                let tint = if *pending { 0.12 + 0.12 * pulse(s.born) } else if lit { 0.24 } else { 0.12 };
                page_box(dc, crate::theme::Rgb::mix(p.bg, ink, tint).colorref(), crate::theme::Rgb::mix(p.bg, ink, 0.4).colorref(), l, r, mid, h, (8.0 * k) as i32);
                let bar = (3.0 * k).round().max(1.0) as i32;
                fill(dc, &rect(l + bar, mid - h / 2 + 2 * bar, l + 2 * bar, mid + h / 2 - 2 * bar), ink.colorref());
                let cx = l + pg.inner + m.line2 / 2;
                sign(dc, *icon, cx, mid, k, 1.0, ink);
                // the label keeps its width; the result takes what is left and ends in «…»
                let words_left = cx + m.line2 / 2 + m.pad;
                let room = (r - pg.inner - words_left - text_width(dc, &row.label) - pg.inner).max(0);
                let result_w = result.as_ref().map_or(0, |r| (text_width(dc, r) + pg.inner).min(room));
                SetTextColor(dc, p.text.colorref());
                let t = wide(&row.label);
                let mut at = rect(cx + m.line2 / 2 + m.pad, mid - h / 2, (r - pg.inner - result_w).max(cx + m.line2), mid + h / 2);
                DrawTextW(dc, t.as_ptr(), t.len() as i32 - 1, &mut at, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
                if let Some(result) = result {
                    SelectObject(dc, s.small);
                    SetTextColor(dc, p.text_dim.colorref());
                    let t = wide(result);
                    let mut at = rect(r - pg.inner - result_w, mid - h / 2, r - pg.inner, mid + h / 2);
                    DrawTextW(dc, t.as_ptr(), t.len() as i32 - 1, &mut at, DT_SINGLELINE | DT_VCENTER | DT_RIGHT | DT_NOPREFIX | DT_END_ELLIPSIS);
                    SelectObject(dc, s.font);
                }
            }
            RowKind::Command(c) => paint_command(dc, s, nav, row, c),
            RowKind::Line { note } => {
                // a line of an opened chip: its words, and its note small and grey right after them
                SetTextColor(dc, p.text.colorref());
                let t = wide(&row.label);
                let words_right = (left + m.gutter + text_width(dc, &row.label)).min(right);
                let mut at = rect(left + m.gutter, top, words_right, bottom);
                DrawTextW(dc, t.as_ptr(), t.len() as i32 - 1, &mut at, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
                if !note.is_empty() && words_right + pg.inner < right {
                    SelectObject(dc, s.small);
                    SetTextColor(dc, p.text_dim.colorref());
                    let t = wide(note);
                    let mut at = rect(words_right + pg.inner, top, right, bottom);
                    DrawTextW(dc, t.as_ptr(), t.len() as i32 - 1, &mut at, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
                    SelectObject(dc, s.font);
                }
            }
            RowKind::More { .. } => {
                SetTextColor(dc, if hot { p.accent } else { p.text_dim }.colorref());
                let t = wide(&row.label);
                let mut at = rect(left + m.gutter, top, right, bottom);
                DrawTextW(dc, t.as_ptr(), t.len() as i32 - 1, &mut at, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
            }
            _ => {}
        }
    }
}

/// The colour of a group of cards: Daimo's tools the accent, the assistant's own grey, moves and settings the third.
fn group_ink(p: &Palette, group: Group) -> crate::theme::Rgb {
    match group {
        Group::Daimo => p.accent,
        Group::Own => p.text_dim,
        Group::Place => p.place,
    }
}

/// A command of the grammar as a card: a bar of its group, its name, what it does, its marker in coloured parts (the
/// name in the colour of its group, the arguments in the third colour, brackets and separators grey), an example, and
/// its arguments as a small table of a name and plain words.
unsafe fn paint_command<C: Act, S: Slide<Act = C>>(dc: HDC, s: &State<C, S>, nav: &Nav<C, S>, row: &Row<C, S>, c: &CommandCard) {
    let (m, k, p, pg) = (&s.metrics, s.scale, &s.palette, &nav.page);
    let (l, r) = row.aside;
    let (top, bottom) = (row.top + m.pad / 2, row.top + row.height - m.pad / 2);
    let ink = group_ink(p, c.group);
    page_box(dc, crate::theme::Rgb::mix(p.bg, p.hover, 0.45).colorref(), p.separator.colorref(), l, r, (top + bottom) / 2, bottom - top, (10.0 * k) as i32);
    let bar = (3.0 * k).round().max(1.0) as i32;
    fill(dc, &rect(l + bar, top + 3 * bar, l + 2 * bar, bottom - 3 * bar), ink.colorref());
    let x = l + pg.inner + 2 * bar;
    let mut y = top + m.pad + m.pad / 2;
    let text = |font: HFONT, ink: crate::theme::Rgb, words: &str, x: i32, y: i32, h: i32, right: i32| {
        SelectObject(dc, font);
        SetTextColor(dc, ink.colorref());
        let t = wide(words);
        let mut at = rect(x, y, right, y + h);
        DrawTextW(dc, t.as_ptr(), t.len() as i32 - 1, &mut at, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
    };
    text(nav.group_font, p.text, &c.name, x, y, m.row_h, r - pg.inner);
    y += m.row_h;
    text(s.small, p.text_dim, &c.about, x, y, m.line2, r - pg.inner);
    y += m.line2;
    // the marker, piece by piece in the colour of what each piece is
    SelectObject(dc, s.font);
    let mut px = x;
    for (token, piece) in &c.syntax {
        let color = match token {
            Token::Name => ink,
            Token::Arg => p.place,
            Token::Bracket | Token::Sep => p.text_dim,
        };
        text(s.font, color, piece, px, y, m.row_h, r - pg.inner);
        SelectObject(dc, s.font);
        px += text_width(dc, piece);
    }
    y += m.row_h;
    text(s.small, p.text_dim, &c.example, x, y, m.line2, r - pg.inner);
    y += m.line2;
    SelectObject(dc, s.small);
    let column = c.args.iter().map(|(name, _)| text_width(dc, name)).max().unwrap_or(0) + pg.inner;
    for (name, words) in &c.args {
        text(s.small, p.place, name, x, y, m.line2, x + column);
        text(s.small, p.text, words, x + column, y, m.line2, r - pg.inner);
        y += m.line2;
    }
    SelectObject(dc, s.font);
}

/// The button beside the text field: a sign of the link out and its words, lit under the pointer.
unsafe fn paint_app_button<C: Act, S: Slide<Act = C>>(dc: HDC, s: &State<C, S>, words: &str, icon: Icon, span: (i32, i32), mid: i32, hot: bool) {
    let (m, k, p) = (&s.metrics, s.scale, &s.palette);
    let h = m.row_h;
    let ground = if hot { p.hover } else { crate::theme::Rgb::mix(p.bg, p.hover, 0.6) };
    page_box(dc, ground.colorref(), if hot { p.accent } else { p.separator }.colorref(), span.0, span.1, mid, h, (8.0 * k) as i32);
    let cx = span.0 + m.pad * 2 + m.line2 / 2;
    sign(dc, icon, cx, mid, k, 1.0, p.accent);
    SetTextColor(dc, if hot { p.hover_text } else { p.text }.colorref());
    let t = wide(words);
    let mut at = rect(cx + m.line2 / 2 + m.pad, mid - h / 2, span.1 - m.pad, mid + h / 2);
    DrawTextW(dc, t.as_ptr(), t.len() as i32 - 1, &mut at, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
}

/// The column of sections at the left of the settings window: the name of the window, then each section with its
/// sign, the chosen one lit with the accent bar of the menu's highlight.
unsafe fn paint_nav<C: Act, S: Slide<Act = C>>(dc: HDC, s: &State<C, S>, nav: &Nav<C, S>) {
    let (m, k, p) = (&s.metrics, s.scale, &s.palette);
    let side = crate::theme::Rgb::mix(p.bg, p.hover, 0.35);
    fill(dc, &rect(0, 0, nav.width, nav.client.1), side.colorref());
    SetBkMode(dc, TRANSPARENT as i32);
    SelectObject(dc, nav.title_font);
    SetTextColor(dc, p.text.colorref());
    let title = wide(&nav.title);
    let mut at = rect(title_left(m, nav.sidebar), m.pad, nav.width - m.pad * 2, m.pad + m.head_h);
    DrawTextW(dc, title.as_ptr(), title.len() as i32 - 1, &mut at, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
    SelectObject(dc, s.font);
    // «Новый чат» in a row of its own under the name, its sign where the chats have theirs, as in Codex
    if nav.add.is_some() {
        let (y0, y1) = new_chat_span(m);
        let hot = nav.hot == Some(Hot::Add);
        // as in Codex: the pencil and the words in the ink of the text, lit only under the pointer, a line before the chats
        if hot {
            let lit = crate::theme::Rgb::mix(side, p.hover, 0.6).colorref();
            page_box(dc, lit, lit, m.pad, nav.width - m.pad, (y0 + y1) / 2, y1 - y0, (6.0 * k) as i32);
        }
        sign(dc, Icon::Pencil, m.pad * 2 + m.gutter / 2, (y0 + y1) / 2, k, 1.0, if hot { p.accent } else { p.text });
        SetTextColor(dc, p.text.colorref());
        let words = wide(&crate::locale::strings(&s.locale).t("main.new_chat"));
        let mut text = rect(m.pad * 2 + m.gutter + m.pad, y0, nav.width - m.pad * 2, y1);
        DrawTextW(dc, words.as_ptr(), words.len() as i32 - 1, &mut text, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
        SelectObject(dc, s.font);
        let under = nav.top(m) - m.pad / 2;
        line(dc, p.separator.colorref(), 1, &[(m.pad * 2, under), (nav.width - m.pad * 2, under)]);
    }
    let (top, row) = (nav.top(m), nav.step(m));
    let two = row > nav_step(m, false);
    let bottom = nav.client.1 - nav.footer_h(m);
    let clip = SaveDC(dc);
    IntersectClipRect(dc, 0, top, nav.width, bottom);
    for (i, section) in nav.sections.iter().enumerate() {
        let y0 = top + i as i32 * row - nav.scroll;
        let y1 = y0 + row - m.pad;
        if y1 <= top || y0 >= bottom {
            continue; // scrolled out of the column
        }
        let lit = if i == nav.chosen { Some(p.hover) } else if nav.hover == Some(i) { Some(crate::theme::Rgb::mix(side, p.hover, 0.6)) } else { None };
        if let Some(lit) = lit {
            let brush = CreateSolidBrush(lit.colorref());
            let (ob, op) = (SelectObject(dc, brush), SelectObject(dc, GetStockObject(NULL_PEN)));
            let r = (6.0 * k) as i32;
            RoundRect(dc, m.pad, y0, nav.width - m.pad + 1, y1 + 1, r, r);
            SelectObject(dc, ob);
            SelectObject(dc, op);
            DeleteObject(brush);
        }
        if i == nav.chosen {
            let (bar, inset) = ((3.0 * k).round() as i32, (7.0 * k) as i32);
            fill(dc, &rect(m.pad, y0 + inset, m.pad + bar, y1 - inset), p.accent.colorref());
        }
        let first = if two { y0 + m.row_h / 2 + m.pad / 2 } else { (y0 + y1) / 2 };
        // a chat: the microphone of the voice chat lit; on another chat under the pointer a dim one that moves the
        // voice to it; else the sign of the chat, dim
        let hovered = nav.hover == Some(i);
        let (icon, ink) = match section.chat.as_ref() {
            Some(c) if c.voiced => (Icon::Mic, p.accent),
            Some(c) if hovered && c.voice.is_some() => (Icon::Mic, if nav.hot == Some(Hot::Mic(i)) { p.accent } else { p.text_dim }),
            Some(_) => (section.icon, p.text_dim),
            None => (section.icon, p.accent),
        };
        sign(dc, icon, m.pad * 2 + m.gutter / 2, first, k, 1.15, ink);
        let menu = hovered && section.chat.as_ref().is_some_and(|c| c.menu.is_some());
        let end = nav.width - m.pad * 2 - if menu { m.arrow } else { 0 };
        if menu {
            sign(dc, Icon::Wait, nav.width - m.pad * 2 - m.arrow / 2, first, k, 1.1, if nav.hot == Some(Hot::Menu(i)) { p.accent } else { p.text_dim });
        }
        SetTextColor(dc, if i == nav.chosen { p.hover_text } else { p.text }.colorref());
        let label = wide(&section.label);
        let line_bottom = if two { y0 + m.row_h } else { y1 };
        let mut text = rect(m.pad * 2 + m.gutter + m.pad, y0, end, line_bottom);
        DrawTextW(dc, label.as_ptr(), label.len() as i32 - 1, &mut text, DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
        // a chat: its day, provider and model in grey under its title
        if let Some(chat) = section.chat.as_ref().filter(|_| two) {
            SelectObject(dc, s.small);
            SetTextColor(dc, p.text_dim.colorref());
            let about = wide(&chat.about);
            let mut under = rect(m.pad * 2 + m.gutter + m.pad, y0 + m.row_h - m.pad, end, y1);
            DrawTextW(dc, about.as_ptr(), about.len() as i32 - 1, &mut under, DT_SINGLELINE | DT_TOP | DT_NOPREFIX | DT_END_ELLIPSIS);
            SelectObject(dc, s.font);
        }
    }
    RestoreDC(dc, clip);
    // the bar of buttons, as the user bar of Discord without the name of the account: the microphone and the voice,
    // each with its chevron to its section of the settings, then the gear
    if !nav.bar.is_empty() {
        let h = nav.footer_h(m);
        let top = nav.client.1 - h;
        let mid = top + h / 2;
        fill(dc, &rect(0, top, nav.width, nav.client.1), side.colorref());
        line(dc, p.separator.colorref(), 1, &[(m.pad * 2, top), (nav.width - m.pad * 2, top)]);
        let lit = crate::theme::Rgb::mix(side, p.hover, 0.6).colorref();
        for (i, (b, (main, more))) in nav.bar.iter().zip(nav.bar_spans(m)).enumerate() {
            if nav.hot == Some(Hot::Bar(i, false)) {
                page_box(dc, lit, lit, main.0, main.1, mid, m.row_h, (6.0 * k) as i32);
            }
            sign(dc, b.icon, (main.0 + main.1) / 2, mid, k, 1.15, if b.on { p.text } else { p.text_dim });
            if let Some(more) = more {
                if nav.hot == Some(Hot::Bar(i, true)) {
                    page_box(dc, lit, lit, more.0, more.1, mid, m.row_h, (6.0 * k) as i32);
                }
                sign(dc, Icon::Chevron, (more.0 + more.1) / 2, mid, k, 0.7, p.text_dim);
            }
        }
    }
}

/// The settings window at the size of its inside: the column of sections, and the rows of the chosen section at its
/// right, drawn as a menu draws them and scrolled under their header.
unsafe fn paint_settings<C: Act, S: Slide<Act = C>>(dc: HDC, s: &State<C, S>, nav: &Nav<C, S>) {
    let (cw, ch) = nav.client;
    let canvas = CreateCompatibleDC(dc);
    let cb = CreateCompatibleBitmap(dc, cw.max(1), ch.max(1));
    let co = SelectObject(canvas, cb);
    fill(canvas, &rect(0, 0, cw, ch), s.palette.bg.colorref());
    paint_nav(canvas, s, nav);
    // the page into a buffer as tall as the window: the header as it is, the rows under it moved by the scroll, and
    // only the rows that show are painted (a long chat painted whole at each frame flickered and lagged)
    let w = s.size.0.max(1);
    let head = s.head_bottom();
    let ch = ch - nav.band(&s.metrics);
    let mem = CreateCompatibleDC(dc);
    let bmp = CreateCompatibleBitmap(dc, w, ch.max(1));
    let old = SelectObject(mem, bmp);
    fill(mem, &rect(0, 0, w, ch.max(1)), s.palette.bg.colorref());
    let saved = SaveDC(mem);
    IntersectClipRect(mem, 0, 0, w, head);
    paint_page(mem, s, nav, (0, head));
    RestoreDC(mem, saved);
    let saved = SaveDC(mem);
    SetWindowOrgEx(mem, 0, s.scroll, null_mut());
    IntersectClipRect(mem, 0, head + s.scroll, w, ch + s.scroll);
    paint_page(mem, s, nav, (head + s.scroll, ch + s.scroll));
    RestoreDC(mem, saved);
    BitBlt(canvas, nav.width, 0, w, ch, mem, 0, 0, SRCCOPY);
    if ch < nav.client.1 {
        let (m, k, p) = (&s.metrics, s.scale, &s.palette);
        line(canvas, p.separator.colorref(), 1, &[(nav.width + nav.page.margin, ch), (cw - nav.page.margin, ch)]);
        // the field in its box with the send arrow in its right end, as in the Claude app; the model under it
        let lay = nav.band_layout(m);
        let (first, second) = nav.band_lines(m);
        let send_hot = nav.hot == Some(Hot::Send);
        let ground = crate::theme::Rgb::mix(p.bg, p.hover, 0.5).colorref();
        page_box(canvas, ground, if send_hot { p.accent } else { p.separator }.colorref(), nav.width + lay.attach.0, nav.width + lay.send.1, first, m.row_h + m.pad, (8.0 * k) as i32);
        sign(canvas, Icon::Send, nav.width + (lay.send.0 + lay.send.1) / 2, first, k, 1.0, if send_hot { p.accent } else { p.text_dim });
        // the paperclip in the left end of the box, and under the field the staged image with its cross
        if nav.attachment_chat().is_some() {
            let clip_hot = nav.hot == Some(Hot::Attach);
            sign(canvas, Icon::Paperclip, nav.width + (lay.attach.0 + lay.attach.1) / 2, first, k, 1.0, if clip_hot { p.accent } else { p.text_dim });
            let caption = nav.attachment.caption(crate::locale::strings(&s.locale));
            if !caption.is_empty() {
                SelectObject(canvas, s.font);
                SetBkMode(canvas, TRANSPARENT as i32);
                let remove_hot = nav.hot == Some(Hot::RemoveAttachment);
                let words = if nav.attachment.removable() { format!("{caption}  ×") } else { caption };
                SetTextColor(canvas, if remove_hot { p.accent } else { p.text_dim }.colorref());
                let mut r = rect(nav.width + lay.detail.0, second - m.row_h / 2, nav.width + lay.detail.1, second + m.row_h / 2);
                let w: Vec<u16> = words.encode_utf16().collect();
                DrawTextW(canvas, w.as_ptr(), w.len() as i32, &mut r, DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
            }
        }
        if let (Some((words, c)), Some(span)) = (&nav.handoff, lay.handoff) {
            SelectObject(canvas, s.font);
            SetBkMode(canvas, TRANSPARENT as i32);
            paint_app_button(canvas, s, words, c.icon(), (nav.width + span.0, nav.width + span.1), second, nav.hot == Some(Hot::Handoff));
        }
        for (i, ((words, c), span)) in nav.app.iter().zip(lay.buttons).enumerate() {
            SelectObject(canvas, s.font);
            SetBkMode(canvas, TRANSPARENT as i32);
            paint_app_button(canvas, s, words, c.icon(), (nav.width + span.0, nav.width + span.1), second, nav.hot == Some(Hot::Band(i)));
        }
    }
    paint_scrollbar(canvas, s, ScrollPane::Column);
    paint_scrollbar(canvas, s, ScrollPane::Page);
    if let Some(bounds) = slash_bounds(nav, &s.metrics) {
        let p = &s.palette;
        SelectObject(canvas, s.font);
        SetBkMode(canvas, TRANSPARENT as i32);
        page_box(canvas, p.hover.colorref(), p.separator.colorref(), bounds.left, bounds.right,
            (bounds.top + bounds.bottom) / 2, bounds.bottom - bounds.top, s.metrics.pad);
        let words = crate::locale::strings(&s.locale).t("chat.slash.cls");
        paint_hint_button(canvas, &format!("{CLEAR_SCREEN_COMMAND}  {words}"), bounds, &s.metrics, p, false, false, false);
    }
    if nav.sidebar {
        // the button in the left corner, the same place with the column shown or hidden; its edge lit while held
        let (m, k, p) = (&s.metrics, s.scale, &s.palette);
        let (l, t, r, b) = sidebar_toggle(m);
        let hot = nav.hot == Some(Hot::Sidebar);
        if hot {
            let lit = crate::theme::Rgb::mix(p.bg, p.hover, 0.8).colorref();
            page_box(canvas, lit, lit, l, r, (t + b) / 2, b - t, (6.0 * k) as i32);
        }
        sign(canvas, Icon::Sidebar, (l + r) / 2, (t + b) / 2, k, 1.0, if hot { p.accent } else { p.text_dim });
        if nav.resizing {
            line(canvas, p.accent.colorref(), (k.round() as i32).max(1) * 2, &[(nav.width, 0), (nav.width, nav.client.1)]);
        }
    }
    if nav.frame {
        paint_caption(canvas, s, nav, cw);
    }
    BitBlt(dc, 0, 0, cw, nav.client.1, canvas, 0, 0, SRCCOPY);
    SelectObject(mem, old);
    DeleteObject(bmp);
    DeleteDC(mem);
    SelectObject(canvas, co);
    DeleteObject(cb);
    DeleteDC(canvas);
}

/// The buttons of the frame of a window of its own in the corner of its top, as those of Windows: a line, a square
/// (two when maximised), a cross; under the pointer the ground lights, red under the cross.
unsafe fn paint_caption<C: Act, S: Slide<Act = C>>(dc: HDC, s: &State<C, S>, nav: &Nav<C, S>, width: i32) {
    let (k, p) = (s.scale, &s.palette);
    let (bw, bh) = Nav::<C, S>::caption_button(&s.metrics);
    let g = (5.0 * k).round() as i32;
    let pen = (k.round() as i32).max(1);
    for (i, (l, r)) in caption_spans(width, bw).into_iter().enumerate() {
        let hot = nav.hot == Some(Hot::Caption(i));
        if hot {
            fill(dc, &rect(l, 0, r, bh), if i == 2 { crate::theme::Rgb(196, 43, 28) } else { p.hover }.colorref());
        }
        let ink = if hot && i == 2 { crate::theme::Rgb(255, 255, 255) } else { p.text }.colorref();
        let (cx, cy) = ((l + r) / 2, bh / 2);
        match i {
            0 => line(dc, ink, pen, &[(cx - g, cy), (cx + g + 1, cy)]),
            1 if nav.zoomed => {
                let d = (2.0 * k).round() as i32;
                line(dc, ink, pen, &[(cx - g, cy - g + d), (cx + g - d, cy - g + d), (cx + g - d, cy + g), (cx - g, cy + g), (cx - g, cy - g + d)]);
                line(dc, ink, pen, &[(cx - g + d, cy - g + d), (cx - g + d, cy - g), (cx + g, cy - g), (cx + g, cy + g - d), (cx + g - d, cy + g - d)]);
            }
            1 => line(dc, ink, pen, &[(cx - g, cy - g), (cx + g, cy - g), (cx + g, cy + g), (cx - g, cy + g), (cx - g, cy - g)]),
            _ => {
                line(dc, ink, pen, &[(cx - g, cy - g), (cx + g + 1, cy + g + 1)]);
                line(dc, ink, pen, &[(cx + g, cy - g), (cx - g - 1, cy + g + 1)]);
            }
        }
    }
}

/// The head of a hint: `n` tabs of equal width from the left, and the square of the cross (`cross` wide) at the
/// right end.
fn head_spans(width: i32, pad: i32, n: usize, cross: i32) -> (Vec<(i32, i32)>, (i32, i32)) {
    let close = (width - pad - cross, width - pad);
    let room = (close.0 - pad).max(0);
    let each = if n == 0 { 0 } else { room / n as i32 };
    ((0..n as i32).map(|k| (pad + k * each, pad + (k + 1) * each)).collect(), close)
}

/// What a click at `x` in the head of a hint falls on: Some(None) the cross, Some(Some(k)) the tab k.
fn head_hit(x: i32, width: i32, pad: i32, n: usize, cross: i32) -> Option<Option<usize>> {
    let (tabs, close) = head_spans(width, pad, n, cross);
    if (close.0..close.1).contains(&x) {
        return Some(None);
    }
    tabs.iter().position(|&(l, r)| (l..r).contains(&x)).map(Some)
}

fn footer_spans(width: i32, pad: i32) -> [(i32, i32); 2] {
    let middle = width / 2;
    [(pad, middle - pad / 2), (middle + pad / 2, width - pad)]
}

fn footer_button_at(x: i32, spans: [(i32, i32); 2]) -> Option<bool> {
    spans.iter().position(|&(left, right)| (left..right).contains(&x)).map(|index| index == 1)
}

/// Whether a click at `x` falls on the sign at the right end of a row: the corner as wide as the arrow of a submenu,
/// with a little room around it.
pub fn on_action(x: i32, width: i32, m: &Metrics) -> bool {
    x >= width - m.pad - m.arrow - m.pad
}

fn y_of(lparam: LPARAM) -> i32 {
    ((lparam >> 16) & 0xFFFF) as u16 as i16 as i32
}

fn x_of(lparam: LPARAM) -> i32 {
    (lparam & 0xFFFF) as u16 as i16 as i32
}

/// The slider of row `i` moved to the pointer at `x`; whether its value changed.
fn drag_to<C: Act, S: Slide<Act = C>>(s: &mut State<C, S>, i: usize, x: i32) -> bool {
    let span = match s.rows[i].kind {
        RowKind::Setting { .. } => s.rows[i].aside,
        _ => track(&s.rows[i], s.size.0, &s.metrics),
    };
    let (RowKind::Slider { value, min, max, step, slide } | RowKind::Setting { control: Drawn::Slider { value, min, max, step, slide }, .. }) = &mut s.rows[i].kind else { return false };
    let now = value_at(x, span, *min, *max, *step);
    if now == *value {
        return false;
    }
    *value = now;
    let which = *slide;
    set_slider(&mut s.entries, which, now);
    true
}

/// The width of the column of sections of the settings window (0 for a menu): the rows begin right of it.
fn nav_width<C: Act, S: Slide<Act = C>>(kind: u8) -> i32 {
    if kind == MENU {
        return 0;
    }
    slot(kind).with(|p| p.borrow().as_ref().and_then(|b| b.downcast_ref::<State<C, S>>()).and_then(|s| s.nav.as_ref().map(|n| n.width))).unwrap_or(0)
}

/// The point of `lparam` moved `dx` to the left: where it falls among the rows.
fn shifted(lparam: LPARAM, dx: i32) -> LPARAM {
    let (x, y) = (x_of(lparam) - dx, y_of(lparam));
    ((y as u16 as isize) << 16) | (x as u16 as isize)
}

/// The scrollbar of a page under the pointer at `x`, `y` of the page: a press on the thumb takes it (Some(true): the
/// mouse is captured), a press on the track turns a page, a move while it is held scrolls by the same share, the
/// release lets it go. None: not the scrollbar's, the message goes on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ScrollPane {
    Page,
    Column,
}

struct Scrollbar {
    edge: i32,
    head: i32,
    bottom: i32,
    full: i32,
    scroll: i32,
}

impl Scrollbar {
    fn position(&self, min_len: i32) -> Option<(i32, i32)> {
        thumb(self.head, self.bottom, self.full, self.scroll, min_len)
    }
}

impl<C: Act, S: Slide<Act = C>> State<C, S> {
    fn scrollbar(&self, pane: ScrollPane) -> Option<Scrollbar> {
        let width = self.nav.as_ref().map_or(0, |nav| nav.width);
        Some(match pane {
            ScrollPane::Page => {
                let height = self.view().1;
                let bottom = self.footer_strip().map_or(height, |(_, bottom)| bottom);
                Scrollbar { edge: width + self.size.0, head: self.head_bottom(), bottom, full: self.size.1 - (height - bottom), scroll: self.scroll }
            }
            ScrollPane::Column => {
                let nav = self.nav.as_ref()?;
                let head = nav.top(&self.metrics);
                Scrollbar {
                    edge: width, head, bottom: nav.client.1 - nav.footer_h(&self.metrics),
                    full: head + nav.sections.len() as i32 * nav.step(&self.metrics), scroll: nav.scroll,
                }
            }
        })
    }

    fn scroll_thickness(&self) -> i32 {
        (5.0 * self.scale).round().max(2.0) as i32
    }
}

unsafe fn paint_scrollbar<C: Act, S: Slide<Act = C>>(dc: HDC, s: &State<C, S>, pane: ScrollPane) {
    if let Some(bar) = s.scrollbar(pane) {
        if let Some((at, len)) = bar.position(s.metrics.row_h) {
            let thick = s.scroll_thickness();
            let color = if s.thumb_grab.is_some_and(|(held, _)| held == pane) { s.palette.text } else { s.palette.text_dim };
            fill(dc, &rect(bar.edge - thick * 2, at, bar.edge - thick, at + len), color.colorref());
        }
    }
}

fn thumb_mouse<C: Act, S: Slide<Act = C>>(popup: &'static Slot, msg: u32, x: i32, y: i32) -> bool {
    popup.with(|p| {
        let mut b = p.borrow_mut();
        let Some(s) = b.as_mut().and_then(|b| b.downcast_mut::<State<C, S>>()) else { return false };
        if matches!(msg, WM_LBUTTONUP | WM_CAPTURECHANGED) {
            return s.thumb_grab.take().is_some();
        }
        let pane = s.thumb_grab.map_or_else(
            || if s.nav.as_ref().is_some_and(|n| x < n.width) { ScrollPane::Column } else { ScrollPane::Page },
            |(pane, _)| pane,
        );
        let Some(bar) = s.scrollbar(pane) else { return s.thumb_grab.is_some() };
        let Some(at) = bar.position(s.metrics.row_h) else { return s.thumb_grab.is_some() };
        let scroll = match (msg, s.thumb_grab) {
            (WM_MOUSEMOVE, Some((_, grab))) => thumb_scroll(y - grab, bar.head, bar.bottom, bar.full, at.1),
            (WM_LBUTTONDOWN, None) if (bar.edge - 2 * s.scroll_thickness() - 1..bar.edge).contains(&x) && (bar.head..bar.bottom).contains(&y) => {
                let scroll = track_page(y, at, bar.scroll, bar.bottom - bar.head, bar.full - bar.bottom);
                let top = Scrollbar { scroll, ..bar }.position(s.metrics.row_h).unwrap_or(at).0;
                s.thumb_grab = Some((pane, y - top));
                scroll
            }
            _ => return false,
        };
        match pane {
            ScrollPane::Page => s.scroll = scroll,
            ScrollPane::Column => {
                if let Some(nav) = &mut s.nav {
                    nav.scroll = scroll;
                    nav.hover = None;
                    nav.hot = None;
                }
            }
        }
        s.hover = None;
        true
    })
}

/// A click on the bar of tabs of a page: the tab under it is chosen, its first section on the page. Whether it was one.
fn tab_click<C: Act, S: Slide<Act = C>>(popup: &'static Slot, x: i32, y: i32) -> bool {
    popup.with(|p| {
        let mut b = p.borrow_mut();
        let Some(s) = b.as_mut().and_then(|b| b.downcast_mut::<State<C, S>>()).filter(|s| s.drag.is_none()) else { return false };
        let head = s.head_bottom();
        let Some(nav) = s.nav.as_mut() else { return false };
        let Some(i) = (y < head).then(|| tab_at(x, &nav.tab_spans)).flatten() else { return false };
        nav.choose_tab(i);
        s.entries = nav.sections.first().map(|x| x.rows.clone()).unwrap_or_default();
        s.open.clear();
        s.dropped = None;
        s.scroll = 0;
        s.hover = None;
        relayout(s);
        true
    })
}

/// The text field of the main window: a line of Windows' own edit, in the font of the rows; Enter sends its line.
unsafe fn make_edit<C: Act, S: Slide<Act = C>>(hwnd: HWND, kind: u8) {
    let edit = CreateWindowExW(0, wide("EDIT").as_ptr(), null(), WS_CHILD | ES_AUTOHSCROLL as u32, 0, 0, 1, 1, hwnd, null_mut(), GetModuleHandleW(null()), null());
    if edit.is_null() {
        return;
    }
    let old = SetWindowLongPtrW(edit, GWLP_WNDPROC, edit_proc::<C, S> as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT as usize as isize);
    EDIT_PROC.with(|p| p.set(old));
    slot(kind).with(|p| {
        if let Some(s) = p.borrow_mut().as_mut().and_then(|b| b.downcast_mut::<State<C, S>>()) {
            SendMessageW(edit, WM_SETFONT, s.font as WPARAM, 0);
            if let Some(nav) = s.nav.as_mut() {
                nav.edit = edit;
            }
        }
    });
    place_edit::<C, S>(hwnd, kind);
}

/// The text field where the band of its tab is, with the grey words of that tab; hidden on a tab without one.
unsafe fn place_edit<C: Act, S: Slide<Act = C>>(_hwnd: HWND, kind: u8) {
    slot(kind).with(|p| {
        let b = p.borrow();
        let Some(s) = b.as_ref().and_then(|b| b.downcast_ref::<State<C, S>>()) else { return };
        let Some(nav) = s.nav.as_ref() else { return };
        if nav.edit.is_null() {
            return;
        }
        let m = s.metrics;
        let band = nav.band(&m);
        if band == 0 {
            ShowWindow(nav.edit, SW_HIDE);
            return;
        }
        // the field inside its box on the first line of the band, the send arrow at its right
        let (left, right) = nav.band_layout(&m).field;
        let (left, right) = (nav.width + left + nav.page.inner, nav.width + right);
        let (first, _) = nav.band_lines(&m);
        let h = m.row_h - 2 * m.pad;
        SetWindowPos(nav.edit, null_mut(), left, first - h / 2, right - left, h, SWP_NOZORDER | SWP_NOACTIVATE);
        let hint = nav.tabs.get(nav.tab).and_then(|t| t.input.clone()).unwrap_or_default();
        // EM_SETCUEBANNER: the grey words while the field is empty
        SendMessageW(nav.edit, 0x1501, 1, wide(&hint).as_ptr() as LPARAM);
        ShowWindow(nav.edit, SW_SHOW);
    });
}

unsafe fn edit_text(edit: HWND) -> String {
    let mut buf = vec![0u16; (GetWindowTextLengthW(edit) + 1).max(1) as usize];
    let n = GetWindowTextW(edit, buf.as_mut_ptr(), buf.len() as i32);
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// The command suggestions sit immediately above the composer, inside the chat window.
unsafe fn slash_bounds<C: Act, S: Slide<Act = C>>(nav: &Nav<C, S>, m: &Metrics) -> Option<RECT> {
    nav.attachment_chat()?;
    slash_completion(&edit_text(nav.edit))?;
    let top = nav.client.1 - nav.band(m);
    Some(rect(nav.width + nav.page.margin, top - m.row_h - m.pad, nav.client.0 - nav.page.margin, top - m.pad))
}

unsafe fn complete_slash(edit: HWND, command: &str) {
    SetWindowTextW(edit, wide(command).as_ptr());
    // EM_SETSEL: put the caret at the end of the completed command.
    SendMessageW(edit, 0x00b1, command.len(), command.len() as LPARAM);
    SetFocus(edit);
}

/// The line typed in the field goes as the command of the window and the field is emptied: Enter and the send arrow alike.
unsafe fn send_edit<C: Act, S: Slide<Act = C>>(edit: HWND) {
    let text = edit_text(edit);
    if let Some(command) = slash_completion(&text) {
        complete_slash(edit, command);
        return;
    }
    let line = typed_line(&text).unwrap_or_default();
    // the staged image goes with the line, or alone; while it still loads nothing goes
    let sent = slot(MAIN_KIND).with(|p| {
        let mut b = p.borrow_mut();
        let s = b.as_mut().and_then(|b| b.downcast_mut::<State<C, S>>())?;
        let nav = s.nav.as_mut()?;
        let local = line == CLEAR_SCREEN_COMMAND;
        let submission = if local { attachment::Submission { text: line, image: None } } else { nav.attachment.submission(&line)? };
        let command = (nav.send.as_ref()?)(submission);
        s.tx.send(command).ok()?;
        if !local {
            nav.attachment.clear();
        }
        Some(())
    });
    if sent.is_some() {
        SetWindowTextW(edit, wide("").as_ptr());
        if let Some(parent) = Some(windows_sys::Win32::UI::WindowsAndMessaging::GetParent(edit)).filter(|h| !h.is_null()) {
            InvalidateRect(parent, null(), 0);
        }
    }
}

/// An image chosen, pasted or dropped is staged for the chat on the page and loads off the window's thread.
unsafe fn stage_attachment<C: Act, S: Slide<Act = C>>(hwnd: HWND, source: Result<attachment::Source, attachment::Error>) {
    slot(MAIN_KIND).with(|p| {
        let mut b = p.borrow_mut();
        let Some(s) = b.as_mut().and_then(|b| b.downcast_mut::<State<C, S>>()) else { return };
        let name = crate::locale::strings(&s.locale).t("chat.attachment.pasted");
        if let Some(nav) = s.nav.as_mut() {
            if nav.attachment_chat().is_some() {
                nav.attachment.select(source, name);
            }
        }
    });
    InvalidateRect(hwnd, null(), 0);
}

/// The text field's procedure: Enter sends the line typed; the rest is Windows' own.
/// A panic cannot unwind out of a window procedure into Windows: Rust aborts the whole program there (0xc0000409,
/// 2026-11-29). It is caught at the edge instead, the panic hook of the program has written it, and the message gets
/// the answer of `fallback`.
pub fn guarded(f: impl FnOnce() -> LRESULT, fallback: impl FnOnce() -> LRESULT) -> LRESULT {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| fallback())
}

unsafe extern "system" fn edit_proc<C: Act, S: Slide<Act = C>>(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    guarded(|| unsafe { edit_messages::<C, S>(hwnd, msg, wparam, lparam) }, || unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) })
}

unsafe fn edit_messages<C: Act, S: Slide<Act = C>>(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_CHAR && wparam == 0x09 {
        if let Some(command) = slash_completion(&edit_text(hwnd)) {
            complete_slash(hwnd, command);
            return 0;
        }
    }
    if msg == WM_CHAR && wparam == 0x0D {
        send_edit::<C, S>(hwnd);
        return 0;
    }
    // Ctrl+V and Shift+Insert both arrive as WM_PASTE: an image on the clipboard is staged, text is pasted as before
    if msg == WM_PASTE {
        let parent = windows_sys::Win32::UI::WindowsAndMessaging::GetParent(hwnd);
        if let Some(source) = attachment::paste(parent) {
            stage_attachment::<C, S>(parent, source);
            return 0;
        }
    }
    let old = EDIT_PROC.with(|p| p.get());
    // SAFETY: the procedure Windows gave the field before it was replaced
    let old: WNDPROC = std::mem::transmute::<isize, WNDPROC>(old);
    let result = CallWindowProcW(old, hwnd, msg, wparam, lparam);
    if matches!(msg, WM_CHAR | WM_PASTE | WM_CUT | WM_CLEAR | WM_SETTEXT) || msg == WM_KEYDOWN && wparam == 0x2e {
        InvalidateRect(windows_sys::Win32::UI::WindowsAndMessaging::GetParent(hwnd), null(), 0);
    }
    result
}

/// The window procedure of a menu (`K` MENU), of the settings window and of the main window: one way of drawing rows and
/// sending their commands for both.
/// The frame of a window of its own (own_frame): no title bar of Windows (WM_NCCALCSIZE), maximised it keeps inside the
/// screen; its edges and empty top told to Windows (WM_NCHITTEST); its three buttons lit and pressed. None leaves the
/// message to the rest.
unsafe fn frame_message<C: Act, S: Slide<Act = C>>(hwnd: HWND, popup: &'static Slot, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, IsZoomed, PostMessageW, NCCALCSIZE_PARAMS, SC_CLOSE, SC_MAXIMIZE, SC_MINIMIZE, SC_RESTORE, SM_CXFRAME,
        SM_CXPADDEDBORDER, SM_CYFRAME, WM_NCCALCSIZE, WM_NCHITTEST, WM_SYSCOMMAND,
    };
    match msg {
        WM_NCCALCSIZE if wparam != 0 => {
            if IsZoomed(hwnd) != 0 {
                // maximised, Windows puts the frame past the edge of the screen: the inside keeps within it
                let p = &mut *(lparam as *mut NCCALCSIZE_PARAMS);
                let pad = GetSystemMetrics(SM_CXPADDEDBORDER);
                let (fx, fy) = (GetSystemMetrics(SM_CXFRAME) + pad, GetSystemMetrics(SM_CYFRAME) + pad);
                let r = &mut p.rgrc[0];
                (r.left, r.top, r.right, r.bottom) = (r.left + fx, r.top + fy, r.right - fx, r.bottom - fy);
            }
            Some(0)
        }
        WM_NCHITTEST => {
            let mut at = POINT { x: x_of(lparam), y: y_of(lparam) };
            windows_sys::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut at);
            let zoomed = IsZoomed(hwnd) != 0;
            popup.with(|p| {
                let b = p.borrow();
                let s = b.as_ref().and_then(|b| b.downcast_ref::<State<C, S>>())?;
                let nav = s.nav.as_ref()?;
                let m = &s.metrics;
                let (bw, bh) = Nav::<C, S>::caption_button(m);
                let on_button = caption_at(at.x, at.y, nav.client.0, bw, bh).is_some();
                let on_tab = at.x >= nav.width && tab_at(at.x - nav.width, &nav.tab_spans).is_some();
                let (l, t, r, b) = sidebar_toggle(m);
                let on_side = nav.sidebar && (((l..r).contains(&at.x) && (t..b).contains(&at.y)) || on_column_edge(at.x, nav.width, m));
                let caption = at.y < s.head_bottom().max(bh) && !on_button && !on_tab && !on_side;
                Some(frame_hit(at.x, at.y, nav.client, m.pad, caption, zoomed) as LRESULT)
            })
        }
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP => {
            let (x, y) = (x_of(lparam), y_of(lparam));
            let (under, changed) = popup.with(|p| {
                let mut b = p.borrow_mut();
                let s = b.as_mut().and_then(|b| b.downcast_mut::<State<C, S>>())?;
                let m = s.metrics;
                let nav = s.nav.as_mut()?;
                let (bw, bh) = Nav::<C, S>::caption_button(&m);
                let under = caption_at(x, y, nav.client.0, bw, bh);
                let lit = under.map(Hot::Caption);
                let was = nav.hot.filter(|h| matches!(h, Hot::Caption(_)));
                if lit.is_some() {
                    nav.hot = lit;
                    nav.hover = None;
                } else if was.is_some() {
                    nav.hot = None;
                }
                Some((under, lit != was))
            })?;
            if changed {
                InvalidateRect(hwnd, null(), 0);
            }
            let i = under?;
            if msg == WM_LBUTTONUP {
                let command = match i {
                    0 => SC_MINIMIZE,
                    1 if IsZoomed(hwnd) != 0 => SC_RESTORE,
                    1 => SC_MAXIMIZE,
                    _ => SC_CLOSE,
                };
                PostMessageW(hwnd, WM_SYSCOMMAND, command as WPARAM, 0);
            }
            Some(0)
        }
        _ => None,
    }
}

/// The pointer on the button in the corner or on the edge of the column of the main window: a click on the button hides
/// or shows the column, a press on the edge takes it and the pointer drags it to its width (column_dragged), the release
/// lets it go. Some(whether the window changed) when the message was theirs, None when it goes on to the rest.
fn sidebar_mouse<C: Act, S: Slide<Act = C>>(popup: &'static Slot, msg: u32, x: i32, y: i32) -> Option<bool> {
    popup.with(|p| {
        let mut b = p.borrow_mut();
        let s = b.as_mut().and_then(|b| b.downcast_mut::<State<C, S>>())?;
        let (m, scale) = (s.metrics, s.scale);
        let nav = s.nav.as_mut().filter(|n| n.sidebar)?;
        if msg == WM_CAPTURECHANGED && !nav.resizing {
            return None;
        }
        if nav.resizing {
            match msg {
                WM_MOUSEMOVE => nav.width = column_dragged(x, nav.client.0, scale),
                _ => {
                    // let go: the width it came to is the one the column comes back at
                    nav.resizing = false;
                    nav.column = nav.width;
                }
            }
            relayout(s);
            s.scroll = clamp_scroll(s.scroll, s.size.1, s.view().1);
            return Some(true);
        }
        let (l, t, r, bottom) = sidebar_toggle(&m);
        if (l..r).contains(&x) && (t..bottom).contains(&y) {
            let changed = nav.hot != Some(Hot::Sidebar);
            (nav.hot, nav.hover) = (Some(Hot::Sidebar), None);
            if msg == WM_LBUTTONUP {
                nav.toggle_column();
                relayout(s);
                s.scroll = clamp_scroll(s.scroll, s.size.1, s.view().1);
                return Some(true);
            }
            return Some(changed);
        }
        if nav.hot == Some(Hot::Sidebar) {
            // the pointer left the button: its light goes out now
            nav.hot = None;
            if msg == WM_MOUSEMOVE {
                return Some(true);
            }
        }
        if on_column_edge(x, nav.width, &m) {
            if msg == WM_LBUTTONDOWN {
                nav.resizing = true;
                return Some(true);
            }
            return Some(false);
        }
        None
    })
}

unsafe extern "system" fn proc<C: Act, S: Slide<Act = C>, const K: u8>(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    guarded(|| unsafe { messages::<C, S, K>(hwnd, msg, wparam, lparam) }, || unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) })
}

unsafe fn messages<C: Act, S: Slide<Act = C>, const K: u8>(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let popup = slot(K);
    let dx = nav_width::<C, S>(K);
    let w_kind = K != MENU;
    let mouse = matches!(msg, WM_MOUSEMOVE | WM_LBUTTONUP | WM_LBUTTONDOWN);
    if own_frame(K) {
        if let Some(done) = frame_message::<C, S>(hwnd, popup, msg, wparam, lparam) {
            return done;
        }
    }
    // before the scrollbar of the column: its edge is taken a little inside it too
    if K == MAIN_KIND && (mouse || msg == WM_CAPTURECHANGED) {
        if let Some(changed) = sidebar_mouse::<C, S>(popup, msg, x_of(lparam), y_of(lparam)) {
            match msg {
                WM_LBUTTONDOWN => { SetCapture(hwnd); }
                WM_LBUTTONUP => { ReleaseCapture(); }
                _ => {}
            }
            if changed {
                place_edit::<C, S>(hwnd, K);
                InvalidateRect(hwnd, null(), 0);
            }
            return 0;
        }
    }
    if (mouse || msg == WM_CAPTURECHANGED) && thumb_mouse::<C, S>(popup, msg, x_of(lparam), y_of(lparam)) {
        match msg {
            WM_LBUTTONDOWN => { SetCapture(hwnd); }
            WM_LBUTTONUP => { ReleaseCapture(); }
            _ => {}
        }
        InvalidateRect(hwnd, null(), 0);
        return 0;
    }
    if K == MAIN_KIND && msg == WM_SETCURSOR && (lparam & 0xFFFF) as u32 == 1 {
        // HTCLIENT: over the edge of the column, or while it is dragged, the pointer of a split
        let mut at = POINT { x: 0, y: 0 };
        GetCursorPos(&mut at);
        windows_sys::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut at);
        let split = popup.with(|p| p.borrow().as_ref().and_then(|b| b.downcast_ref::<State<C, S>>()).and_then(|s| s.nav.as_ref().map(|n| n.resizing || (n.sidebar && on_column_edge(at.x, n.width, &s.metrics)))))
            .unwrap_or(false);
        if split {
            SetCursor(LoadCursorW(null_mut(), IDC_SIZEWE));
            return 1;
        }
    }
    if w_kind && mouse && x_of(lparam) < dx {
        // the column of sections: a click chooses one, the pointer lights one
        let (x, y) = (x_of(lparam), y_of(lparam));
        let redraw = popup.with(|p| {
            let mut b = p.borrow_mut();
            let s = b.as_mut().and_then(|b| b.downcast_mut::<State<C, S>>())?;
            let m = s.metrics;
            let nav = s.nav.as_mut()?;
            let top = nav.top(&m);
            let at = (y >= top).then(|| section_at(y + nav.scroll, top, nav.step(&m), nav.sections.len())).flatten();
            let on_footer = !nav.bar.is_empty() && y >= nav.client.1 - nav.footer_h(&m);
            // above the chats: the row «Новый чат» makes one
            if y < top || on_footer {
                let lit = if on_footer {
                    bar_at(x, &nav.bar_spans(&m)).map(|(i, more)| Hot::Bar(i, more))
                } else {
                    let (y0, y1) = new_chat_span(&m);
                    (nav.add.is_some() && (m.pad..nav.width - m.pad).contains(&x) && (y0..y1).contains(&y)).then_some(Hot::Add)
                };
                let changed = nav.hot != lit || nav.hover.is_some();
                (nav.hot, nav.hover) = (lit, None);
                if msg == WM_LBUTTONUP {
                    let c = match lit {
                        Some(Hot::Add) => nav.add.clone(),
                        Some(Hot::Bar(i, more)) => nav.bar.get(i).and_then(|b| if more { b.more.clone() } else { Some(b.command.clone()) }),
                        _ => None,
                    };
                    let c = c?;
                    let _ = s.tx.send(c);
                    return Some(());
                }
                return changed.then_some(());
            }
            // the microphone and the «⋯» of a chat's row
            let part = row_part(x, nav.width, &m);
            let extra = at.and_then(|i| {
                let c = nav.sections[i].chat.as_ref()?;
                match part {
                    RowPart::Mic => c.voice.clone().map(|v| (Hot::Mic(i), v)),
                    RowPart::Menu => c.menu.clone().map(|v| (Hot::Menu(i), v)),
                    RowPart::Row => None,
                }
            });
            match msg {
                WM_LBUTTONUP if extra.is_some() => {
                    let (_, c) = extra?;
                    let _ = s.tx.send(c);
                    Some(())
                }
                WM_LBUTTONUP => {
                    let i = at.filter(|&i| i != nav.chosen)?;
                    nav.chosen = i;
                    // a chat: opening it is going on with it, its command goes at once and the page waits for it
                    if let Some(open) = nav.sections[i].chat.as_ref().and_then(|c| c.open.clone()) {
                        nav.pending = Some(nav.sections[i].id.clone());
                        nav.older_asked = None;
                        let _ = s.tx.send(open);
                    }
                    s.entries = nav.sections[i].rows.clone();
                    s.open.clear();
                    s.dropped = None;
                    s.scroll = 0;
                    s.hover = None;
                    relayout(s);
                    to_end(s);
                    Some(())
                }
                WM_MOUSEMOVE => {
                    let lit = extra.map(|(h, _)| h);
                    let changed = nav.hover != at || s.hover.is_some() || nav.hot != lit;
                    (nav.hover, nav.hot) = (at, lit);
                    s.hover = None;
                    changed.then_some(())
                }
                _ => None,
            }
        });
        if redraw.is_some() {
            InvalidateRect(hwnd, null(), 0);
            // a chat opened from the column: the text field is ready for the next message
            if msg == WM_LBUTTONUP && K == MAIN_KIND {
                let edit = popup.with(|p| p.borrow().as_ref().and_then(|b| b.downcast_ref::<State<C, S>>()).and_then(|s| s.nav.as_ref().map(|n| n.edit)));
                if let Some(edit) = edit.filter(|e| !e.is_null()) {
                    place_edit::<C, S>(hwnd, K);
                    SetFocus(edit);
                }
            }
        }
        return 0;
    }
    if K == MAIN_KIND && msg == WM_LBUTTONUP {
        let edit = popup.with(|p| {
            let b = p.borrow();
            let s = b.as_ref()?.downcast_ref::<State<C, S>>()?;
            let nav = s.nav.as_ref()?;
            let bounds = slash_bounds(nav, &s.metrics)?;
            ((bounds.left..bounds.right).contains(&x_of(lparam)) && (bounds.top..bounds.bottom).contains(&y_of(lparam)))
                .then_some(nav.edit)
        });
        if let Some(edit) = edit {
            complete_slash(edit, CLEAR_SCREEN_COMMAND);
            return 0;
        }
    }
    let lparam = if w_kind && mouse { shifted(lparam, dx) } else { lparam };
    if K == MAIN_KIND && mouse {
        // the band under the page: the send arrow in the field and the model under it light under the pointer
        let (x, y) = (x_of(lparam), y_of(lparam));
        let hit = popup.with(|p| {
            let mut b = p.borrow_mut();
            let s = b.as_mut().and_then(|b| b.downcast_mut::<State<C, S>>())?;
            let m = s.metrics;
            let nav = s.nav.as_mut()?;
            let band = nav.band(&m);
            let inside = band > 0 && y >= nav.client.1 - band;
            let (_, second) = nav.band_lines(&m);
            let on_second = y >= second - m.row_h / 2 - m.pad;
            let layout = nav.band_layout(&m);
            let under = if !inside {
                None
            } else if on_second && nav.attachment.removable() && (layout.detail.0..layout.detail.1).contains(&x) {
                Some(BandPart::RemoveAttachment)
            } else {
                band_at(x, on_second, &layout).filter(|part| *part != BandPart::Attach || nav.attachment_chat().is_some())
            };
            let lit = under.map(|u| match u {
                BandPart::Handoff => Hot::Handoff,
                BandPart::Attach => Hot::Attach,
                BandPart::RemoveAttachment => Hot::RemoveAttachment,
                BandPart::Send => Hot::Send,
                BandPart::Button(i) => Hot::Band(i),
            });
            let was = nav.hot.filter(|h| matches!(h, Hot::Handoff | Hot::Attach | Hot::RemoveAttachment | Hot::Send | Hot::Band(_)));
            if lit != was {
                nav.hot = lit;
            }
            let (mut send, mut attach) = (false, None);
            if msg == WM_LBUTTONUP {
                match under {
                    Some(BandPart::Button(i)) => {
                        if let Some((_, c)) = nav.app.get(i) {
                            let _ = s.tx.send(c.clone());
                        }
                    }
                    Some(BandPart::Handoff) => {
                        if let Some((_, c)) = &nav.handoff {
                            let _ = s.tx.send(c.clone());
                        }
                    }
                    Some(BandPart::Send) => send = true,
                    Some(BandPart::Attach) => {
                        let words = crate::locale::strings(&s.locale);
                        attach = Some((words.t("chat.attachment.attach"), words.t("chat.attachment.filter")));
                    }
                    Some(BandPart::RemoveAttachment) => nav.attachment.clear(),
                    None => {}
                }
            }
            let changed = lit != was || matches!(under, Some(BandPart::RemoveAttachment)) && msg == WM_LBUTTONUP;
            Some((inside, changed, send.then_some(nav.edit), attach))
        });
        if let Some((inside, changed, send, attach)) = hit {
            if let Some(edit) = send.filter(|e| !e.is_null()) {
                send_edit::<C, S>(edit);
                SetFocus(edit);
            }
            // the dialog runs its own loop: it opens after the state is let go
            if let Some((title, filter)) = attach {
                if let Some(source) = attachment::choose_file(hwnd, &title, &filter) {
                    stage_attachment::<C, S>(hwnd, source);
                }
            }
            if changed {
                InvalidateRect(hwnd, null(), 0);
            }
            if inside {
                return 0;
            }
        }
    }
    if w_kind && msg == WM_LBUTTONUP && tab_click::<C, S>(popup, x_of(lparam), y_of(lparam)) {
        InvalidateRect(hwnd, null(), 0);
        place_edit::<C, S>(hwnd, K);
        return 0;
    }
    if w_kind && msg == WM_MOUSEMOVE {
        // the pointer on the page: nothing of the column stays lit
        let was_lit = popup.with(|p| {
            let mut b = p.borrow_mut();
            let nav = b.as_mut().and_then(|b| b.downcast_mut::<State<C, S>>()).and_then(|s| s.nav.as_mut())?;
            let lit = nav.hover.is_some() || nav.hot.is_some();
            (nav.hover, nav.hot) = (None, None);
            lit.then_some(())
        });
        if was_lit.is_some() {
            InvalidateRect(hwnd, null(), 0);
        }
    }
    match msg {
        WM_ERASEBKGND => 1,
        // the window resized or maximised: the column, the page and the field follow its new inside
        WM_SIZE if w_kind => {
            let (w, h) = client_of(lparam);
            if w > 0 && h > 0 {
                popup.with(|p| {
                    if let Some(s) = p.borrow_mut().as_mut().and_then(|b| b.downcast_mut::<State<C, S>>()) {
                        let at_end = s.scroll >= (s.size.1 - s.view().1).max(0);
                        if let Some(nav) = s.nav.as_mut() {
                            nav.client = (w, h);
                            nav.zoomed = wparam == 2; // SIZE_MAXIMIZED
                        }
                        relayout(s);
                        s.scroll = if at_end && s.nav.as_ref().is_some_and(|n| n.on_chat()) { i32::MAX } else { s.scroll };
                        s.scroll = clamp_scroll(s.scroll, s.size.1, s.view().1);
                    }
                });
                place_edit::<C, S>(hwnd, K);
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_DROPFILES if K == MAIN_KIND => {
            // a file dropped on the page of a chat is staged for it; dropped anywhere else it is let go
            let accepts = |point: POINT| popup.with(|p| {
                p.borrow().as_ref().and_then(|b| b.downcast_ref::<State<C, S>>()).and_then(|s| s.nav.as_ref())
                    .is_some_and(|n| point.x >= n.width && n.attachment_chat().is_some())
            });
            if let Some(source) = attachment::dropped_file(wparam as attachment::Hdrop, accepts) {
                stage_attachment::<C, S>(hwnd, source);
            }
            0
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            popup.with(|p| {
                let b = p.borrow();
                let state = b.as_ref().and_then(|b| b.downcast_ref::<State<C, S>>());
                if let Some((s, Some(nav))) = state.map(|s| (s, s.nav.as_ref())) {
                    paint_settings(dc, s, nav);
                } else if let Some(s) = state {
                    let (w, h) = s.size;
                    let (view_h, head) = (s.view().1, s.head_bottom());
                    let mem = CreateCompatibleDC(dc);
                    let bmp = CreateCompatibleBitmap(dc, w, h);
                    let old = SelectObject(mem, bmp);
                    paint(mem, s);
                    BitBlt(dc, 0, 0, w, head, mem, 0, 0, SRCCOPY);
                    let (footer_source, footer_view) = s.footer_strip().unwrap_or((h, view_h));
                    BitBlt(dc, 0, head, w, footer_view - head, mem, 0, head + s.scroll, SRCCOPY);
                    if footer_view < view_h {
                        BitBlt(dc, 0, footer_view, w, view_h - footer_view, mem, 0, footer_source, SRCCOPY);
                    }
                    paint_scrollbar(dc, s, ScrollPane::Page);
                    SelectObject(mem, old);
                    DeleteObject(bmp);
                    DeleteDC(mem);
                }
            });
            EndPaint(hwnd, &ps);
            0
        }
        WM_TIMER => {
            // a timed hint keeps its remaining time while the pointer is over it (PopupClock)
            let (now, over) = (Instant::now(), pointer_over(hwnd));
            popup.with(|p| {
                let mut b = p.borrow_mut();
                if let Some(s) = b.as_mut().and_then(|b| b.downcast_mut::<State<C, S>>()) {
                    s.clock.sample(now, over);
                }
            });
            // a short note whose time is up closes by itself
            let due = popup.with(|p| p.borrow().as_ref().and_then(|b| b.downcast_ref::<State<C, S>>()).and_then(|s| s.timed.map(|(from, total)| s.clock.time.saturating_duration_since(from) >= total)).unwrap_or(false));
            if due {
                DestroyWindow(hwnd);
                return 0;
            }
            let timed = popup.with(|p| p.borrow().as_ref().and_then(|b| b.downcast_ref::<State<C, S>>()).is_some_and(|s| s.timed.is_some()));
            if timed {
                InvalidateRect(hwnd, null(), 0); // the countdown ring moves
            }
            let mut button_moved = false;
            let frame = popup.with(|p| {
                let mut b = p.borrow_mut();
                let s = b.as_mut().and_then(|b| b.downcast_mut::<State<C, S>>())?;
                tick(s);
                // an image that finished loading shows its name under the field
                if s.nav.as_mut().is_some_and(|n| n.attachment.refresh()) {
                    s.dirty = true;
                }
                let button = |s: &State<C, S>| s.nav.as_ref().map(|n| n.app_w.clone());
                let before = button(s);
                let renewed = renew(s);
                button_moved = button(s) != before;
                // a window of its own is drawn again only when something on it changed
                let animating = s.rows.iter().any(|row| matches!(row.kind, RowKind::Card { pending: true, .. }));
                let changed = !w_kind || s.dirty || animating || frame_changed(&s.painted, &s.glide);
                if changed {
                    (s.painted, s.dirty) = (s.glide, false);
                }
                Some((s.alpha, s.layered, renewed, changed))
            });
            if button_moved {
                place_edit::<C, S>(hwnd, K); // the chat on the page has another app, or none: the field makes room
            }
            if let (Some((_, _, Some((x, y, w, h)), _)), false) = (frame, w_kind) {
                SetWindowPos(hwnd, null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            let changed = frame.is_some_and(|(_, _, _, changed)| changed);
            let frame = frame.map(|(a, l, _, _)| (a, l));
            if let Some((alpha, layered)) = frame {
                if layered && alpha < 255 {
                    SetLayeredWindowAttributes(hwnd, 0, alpha, LWA_ALPHA);
                } else if layered {
                    // fully there: a plain window again, which brings its shadow back
                    let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex & !(WS_EX_LAYERED as isize));
                    popup.with(|p| {
                        if let Some(s) = p.borrow_mut().as_mut().and_then(|b| b.downcast_mut::<State<C, S>>()) {
                            s.layered = false;
                        }
                    });
                }
                if changed || (layered && alpha < 255) {
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            0
        }
        WM_LBUTTONDOWN => {
            if K == MENU && !hint_is_open() {
                window_trace(|| "menu received mouse down".into());
            }
            let grabbed = popup.with(|p| {
                let mut b = p.borrow_mut();
                let s = b.as_mut().and_then(|b| b.downcast_mut::<State<C, S>>())?;
                let i = hit(&s.rows, &s.metrics, content_y(y_of(lparam), s.scroll, s.head_bottom()))?;
                let (x, r, pad) = (x_of(lparam), &s.rows[i], s.metrics.pad);
                let grabs = match r.kind {
                    RowKind::Slider { .. } => true,
                    RowKind::Setting { control: Drawn::Slider { .. }, .. } => (r.aside.0 - 2 * pad..r.aside.1 + 2 * pad).contains(&x),
                    _ => false,
                };
                grabs.then(|| {
                    s.drag = Some(i);
                    drag_to(s, i, x_of(lparam));
                })
            });
            if grabbed.is_some() {
                SetCapture(hwnd);
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_MOUSEWHEEL => {
            // a wheel notch moves the rows by three of them; the header stays
            let delta = ((wparam >> 16) & 0xFFFF) as i16 as i32;
            let mut at = POINT { x: x_of(lparam), y: y_of(lparam) };
            windows_sys::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut at);
            popup.with(|p| {
                if let Some(s) = p.borrow_mut().as_mut().and_then(|b| b.downcast_mut::<State<C, S>>()) {
                    let step = 3 * s.metrics.row_h * delta / 120;
                    let m = s.metrics;
                    if let Some(nav) = s.nav.as_mut().filter(|n| at.x < n.width) {
                        // over the column: the column scrolls
                        let room = nav.client.1 - nav.footer_h(&m);
                        nav.scroll = column_scroll(nav.scroll - step, nav.sections.len(), nav.step(&m), nav.top(&m), room);
                        return;
                    }
                    let was = s.scroll;
                    s.scroll = clamp_scroll(s.scroll - step, s.size.1, s.view().1);
                    s.hover = None;
                    // up past the first line of a chat: its older lines are asked for, once for each page
                    let rows = s.entries.len();
                    if let Some(nav) = s.nav.as_mut().filter(|_| delta > 0 && was == 0) {
                        let older = nav.sections.get(nav.chosen).and_then(|x| x.chat.as_ref()).and_then(|c| c.older.clone());
                        if let Some(c) = older.filter(|_| nav.older_asked != Some(rows)) {
                            nav.older_asked = Some(rows);
                            let _ = s.tx.send(c);
                        }
                    }
                }
            });
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_MOUSEMOVE => {
            let changed = popup.with(|p| {
                let mut b = p.borrow_mut();
                let s = b.as_mut().and_then(|b| b.downcast_mut::<State<C, S>>())?;
                if let Some(i) = s.drag {
                    // held: the knob follows the pointer even off the row, the highlight stays on the slider
                    return drag_to(s, i, x_of(lparam)).then_some(());
                }
                let (x, y) = (x_of(lparam), y_of(lparam));
                s.pointer = x;
                let now = s.row_hit(x, y);
                let footer = s.footer_hit(x, y);
                let changed = now != s.hover || footer != s.footer_hover;
                s.hover = now;
                s.footer_hover = footer;
                changed.then_some(())
            });
            if changed.is_some() {
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_LBUTTONUP => {
            if K == MENU && !hint_is_open() {
                window_trace(|| "menu received mouse up".into());
            }
            enum Next<K> {
                Nothing,
                Send(K, UnboundedSender<K>),
                /// a slider let go: its value is sent and the menu stays open for the next one
                Set(K, UnboundedSender<K>),
                Resize(i32, i32, i32, i32),
            }
            let next = popup.with(|p| {
                let mut b = p.borrow_mut();
                let Some(s) = b.as_mut().and_then(|b| b.downcast_mut::<State<C, S>>()) else { return Next::Nothing };
                if let Some(i) = s.drag.take() {
                    drag_to(s, i, x_of(lparam));
                    return match s.rows[i].kind {
                        RowKind::Slider { value, slide, .. } | RowKind::Setting { control: Drawn::Slider { value, slide, .. }, .. } => Next::Set(slide.command(value), s.tx.clone()),
                        _ => Next::Nothing,
                    };
                }
                let (x, y) = (x_of(lparam), y_of(lparam));
                if s.nav.is_some() {
                    // the page: a command is sent and the list dropped down goes up; a header folds; a list drops
                    let what = s.row_hit(x, y).map_or(Click::Nothing, |i| click(&s.rows[i], x));
                    let dropped = s.dropped.take();
                    match what.clone() {
                        Click::Fold(path) => {
                            if !s.open.remove(&path) {
                                s.open.insert(path);
                            }
                        }
                        Click::Drop(path) if dropped.as_deref() != Some(path.as_str()) => s.dropped = Some(path),
                        _ => {}
                    }
                    relayout(s);
                    s.hover = None;
                    s.scroll = clamp_scroll(s.scroll, s.size.1, s.view().1);
                    return match what {
                        Click::Send(c) => Next::Send(c, s.tx.clone()),
                        _ => Next::Resize(0, 0, 0, 0),
                    };
                }
                if let Some(primary_button) = s.footer_hit(x, y) {
                    if let Some(RowKind::HintFooter { secondary, primary }) = s.rows.last().map(|row| &row.kind) {
                        let command = if primary_button { &primary.1 } else { &secondary.1 };
                        return Next::Send(command.clone(), s.tx.clone());
                    }
                }
                // the cross of a hint holding one thing stands in its corner, over the first line
                if let Some(RowKind::HintTabs { tabs, close }) = s.rows.first().map(|r| &r.kind) {
                    let (_, cross) = head_spans(s.size.0, s.metrics.pad, 0, s.metrics.line2);
                    let top = s.rows[0].top;
                    if tabs.is_empty() && (cross.0..cross.1).contains(&x) && (top..top + s.metrics.line2).contains(&y) {
                        return Next::Set(close.clone(), s.tx.clone());
                    }
                }
                let Some(i) = s.row_hit(x, y) else { return Next::Nothing };
                match s.rows[i].kind.clone() {
                    RowKind::Choice { command } => Next::Send(command, s.tx.clone()),
                    RowKind::HintTabs { tabs, close } => match head_hit(x_of(lparam), s.size.0, s.metrics.pad, tabs.len(), s.metrics.line2) {
                        // the hint stays: what remains of it is drawn again by its program
                        Some(None) => Next::Set(close, s.tx.clone()),
                        Some(Some(t)) => Next::Set(tabs[t].2.clone(), s.tx.clone()),
                        None => Next::Nothing,
                    },
                    // the right part of a row with an action is the action
                    RowKind::Item { action: Some((_, c)), .. } if on_action(x_of(lparam), s.size.0, &s.metrics) => Next::Send(c, s.tx.clone()),
                    RowKind::Item { enabled: true, command: Some(c), .. } if c.closes_menu() => Next::Send(c, s.tx.clone()),
                    RowKind::Item { enabled: true, command: Some(c), .. } => Next::Set(c, s.tx.clone()),
                    RowKind::Field { command: c, .. } if c.closes_menu() => Next::Send(c, s.tx.clone()),
                    RowKind::Field { command: c, .. } => Next::Set(c, s.tx.clone()),
                    RowKind::Sub { path, .. } | RowKind::Text { fold: Some((path, _)), .. } => {
                        if !s.open.remove(&path) {
                            s.open.insert(path);
                        }
                        relayout(s);
                        s.hover = None;
                        let view = s.view();
                        s.scroll = clamp_scroll(s.scroll, s.size.1, view.1);
                        let pos = s.position();
                        Next::Resize(pos.0, pos.1, view.0, view.1)
                    }
                    _ => Next::Nothing,
                }
            });
            match next {
                // the settings window stays open whatever its rows send
                Next::Send(c, tx) if w_kind => {
                    let _ = tx.send(c);
                    InvalidateRect(hwnd, null(), 0);
                }
                Next::Send(c, tx) => {
                    let opens_window = c.opens_window();
                    if tx.send(c).is_ok() && opens_window {
                        WINDOW_HANDOFF.with(|h| h.set(true));
                        window_trace(|| "menu sent open-window command".into());
                    } else {
                        DestroyWindow(hwnd);
                    }
                }
                Next::Set(c, tx) => {
                    ReleaseCapture();
                    let _ = tx.send(c);
                    InvalidateRect(hwnd, null(), 0);
                }
                Next::Resize(..) if w_kind => {
                    InvalidateRect(hwnd, null(), 0);
                }
                Next::Resize(x, y, w, h) => {
                    SetWindowPos(hwnd, null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
                    InvalidateRect(hwnd, null(), 0);
                }
                Next::Nothing => {}
            }
            0
        }
        // a window of its own: it stays when another one is in front, Escape closes it
        WM_ACTIVATE if w_kind => DefWindowProcW(hwnd, msg, wparam, lparam),
        // the text field in the colours of the window
        WM_CTLCOLOREDIT if K == MAIN_KIND => {
            let (dc, brush) = (wparam as HDC, popup.with(|p| p.borrow().as_ref().and_then(|b| b.downcast_ref::<State<C, S>>()).map(|s| (s.palette, s.nav.as_ref().map_or(null_mut(), |n| n.edit_brush)))));
            match brush {
                Some((palette, brush)) => {
                    SetTextColor(dc, palette.text.colorref());
                    SetBkColor(dc, crate::theme::Rgb::mix(palette.bg, palette.hover, 0.5).colorref());
                    brush as LRESULT
                }
                None => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }
        WM_KEYDOWN if w_kind => {
            if wparam == VK_ESCAPE as usize {
                let dropped = popup.with(|p| {
                    let mut b = p.borrow_mut();
                    let s = b.as_mut().and_then(|b| b.downcast_mut::<State<C, S>>())?;
                    s.dropped.take()?;
                    relayout(s);
                    s.scroll = clamp_scroll(s.scroll, s.size.1, s.view().1);
                    Some(())
                });
                if dropped.is_some() {
                    InvalidateRect(hwnd, null(), 0);
                } else {
                    DestroyWindow(hwnd);
                }
            }
            0
        }
        WM_ACTIVATE => {
            let inactive = (wparam & 0xFFFF) as u32 == WA_INACTIVE;
            let handoff = WINDOW_HANDOFF.with(|h| h.get());
            if inactive && !hint_is_open() {
                window_trace(|| format!("menu lost activation: handoff={handoff}"));
            }
            if inactive && !kept() && !hint_is_open() && !handoff {
                DestroyWindow(hwnd);
            }
            0
        }
        WM_KEYDOWN => {
            if wparam == VK_ESCAPE as usize && !kept() {
                DestroyWindow(hwnd);
            }
            0
        }
        WM_DESTROY => {
            KillTimer(hwnd, TIMER);
            window_of(K).with(|w| if w.get() == hwnd { w.set(null_mut()) });
            if !w_kind {
                forget_keep();
            }
            popup.with(|p| {
                if let Some(s) = p.borrow_mut().take().and_then(|b| b.downcast::<State<C, S>>().ok()) {
                    DeleteObject(s.font);
                    DeleteObject(s.small);
                    if let Some(nav) = &s.nav {
                        DeleteObject(nav.title_font);
                        DeleteObject(nav.group_font);
                        DeleteObject(nav.edit_brush);
                    }
                }
            });
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, PartialEq)]
    enum T {
        Quit,
        OpenWindow,
    }
    impl Act for T {
        fn closes_menu(&self) -> bool {
            true
        }
        fn opens_window(&self) -> bool {
            matches!(self, T::OpenWindow)
        }
    }
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum V {
        Volume,
    }
    impl Slide for V {
        type Act = T;
        fn text(&self, v: i32) -> String {
            format!("{v}%")
        }
        fn command(&self, _: i32) -> T {
            T::Quit
        }
    }
    type Entry = super::Entry<T, V>;

    const M: Metrics = Metrics { pad: 6, row_h: 30, sep_h: 9, indent: 16, gutter: 28, arrow: 24, min_w: 200, head_h: 0, slide_h: 14, line2: 16 };

    fn item(label: &str) -> Entry {
        Entry::Item { label: label.into(), checked: None, enabled: true, command: Some(T::Quit), action: None }
    }

    fn tree() -> Vec<Entry> {
        vec![
            item("one"),
            Entry::Sub {
                icon: None,
                label: "Claude".into(),
                items: vec![Entry::Sub { icon: None, label: "Модель".into(), items: vec![item("sonnet")] }, item("effort")],
            },
            Entry::Separator,
            item("two"),
        ]
    }

    #[test]
    fn a_menu_with_models_off_keeps_focus_until_the_requested_window_opens() {
        let rows = vec![Entry::Item { label: "Open chat".into(), checked: None, enabled: true,
            command: Some(T::OpenWindow), action: None }];
        let again = rows.clone();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        show(rows, crate::theme::Palette::from_colors(&crate::theme::Colors::new()), tx,
            Box::new(|| crate::tray::State { ring: crate::tray::Ring::Off, core: None, level: 0.0,
                acting: false, error: false, compacting: false, vad: false, recog: false }),
            String::new(), "en".into(), Box::new(move || (again.clone(), String::new())),
            std::time::Duration::from_secs(1), 0.9);
        let hit = POPUP.with(|slot| {
            let slot = slot.borrow();
            let state = slot.as_ref().unwrap().downcast_ref::<State<T, V>>().unwrap();
            let row = state.rows.iter().find(|row| row.label == "Open chat").unwrap();
            (state.size.0 / 2, row.top + row.height / 2)
        });
        unsafe { SendMessageW(find_window(), WM_LBUTTONUP, 0, ((hit.1 << 16) | hit.0) as LPARAM) };
        let kept_for_handoff = is_open();
        unsafe { SendMessageW(find_window(), WM_ACTIVATE, WA_INACTIVE as WPARAM, 0) };
        let kept_during_activation = is_open();
        finish_window_handoff(true);
        assert_eq!(rx.try_recv(), Ok(T::OpenWindow));
        assert!(kept_for_handoff, "the foreground menu is needed until the requested window is shown");
        assert!(kept_during_activation, "the menu must survive deactivation during the window handoff");
        assert!(!is_open(), "the menu closes after the window is shown");
    }

    #[test]
    fn the_chat_model_button_refreshes_without_a_change_in_message_rows() {
        let make = |model: &str| Window::<T, V> {
            title: "Chat test".into(),
            tabs: vec![Tab {
                id: "chat".into(), label: "Chat".into(), input: Some("Type".into()),
                sections: vec![Section {
                    id: "chat-1".into(), icon: Icon::Chat, label: "Chat".into(), rows: vec![item("History")],
                    chat: Some(crate::model::ChatSection {
                        about: model.into(), open: None, older: None, shown: true,
                        band: vec![(model.into(), T::Quit)], handoff: None, menu: None,
                        voiced: false, voice: None,
                    }),
                }],
            }],
            add: None,
            bar: Vec::new(),
        };
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        show_main(make("Old model"), "chat", crate::theme::Palette::from_colors(&crate::theme::Colors::new()),
            tx, Box::new(move || make("New model")), std::time::Duration::ZERO, 8, "en".into(), Box::new(|_| T::Quit));
        let hwnd = window_of(MAIN_KIND).with(|w| w.get());
        let (before, after) = slot(MAIN_KIND).with(|slot| {
            let mut slot = slot.borrow_mut();
            let state = slot.as_mut().unwrap().downcast_mut::<State<T, V>>().unwrap();
            let button = |s: &State<T, V>| s.nav.as_ref().unwrap().app[0].0.clone();
            let before = button(state);
            renew(state);
            (before, button(state))
        });
        unsafe { DestroyWindow(hwnd) };
        assert_eq!(before, "Old model");
        assert_eq!(after, "New model");
    }

    #[test]
    #[ignore = "run in a separate Windows process started with -WindowStyle Hidden"]
    fn the_first_window_is_visible_when_the_process_starts_hidden() {
        use windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible;

        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let palette = crate::theme::Palette::from_colors(&crate::theme::Colors::new());
        let kind = if std::env::var_os("DAIMO_TEST_CHAT").is_some() { MAIN_KIND } else { SETTINGS_KIND };
        let every = std::time::Duration::from_secs(1);
        if kind == MAIN_KIND {
            let make = || Window::<T, V> { title: "Chat test".into(), tabs: Vec::new(), add: None, bar: Vec::new() };
            show_main(make(), "chat", palette, tx, Box::new(make), every, 8, "en".into(), Box::new(|_| T::Quit));
        } else {
            show_settings::<T, V>(Vec::new(), "", "Settings test".into(), palette, tx,
                Box::new(|| (Vec::new(), "Settings test".into())), every, 8);
        }
        let hwnd = window_of(kind).with(|window| window.get());
        assert!(!hwnd.is_null(), "the first request creates a window");
        let visible = unsafe { IsWindowVisible(hwnd) != 0 };
        unsafe { DestroyWindow(hwnd) };
        assert!(visible, "the first request also makes the window visible");
    }

    /// The column of the settings window: a section by its height, none above the first or under the last.
    #[test]
    fn a_section_is_found_by_its_height_in_the_column() {
        assert_eq!(section_at(100, 100, 40, 5), Some(0));
        assert_eq!(section_at(139, 100, 40, 5), Some(0));
        assert_eq!(section_at(140, 100, 40, 5), Some(1));
        assert_eq!(section_at(99, 100, 40, 5), None, "the name of the window");
        assert_eq!(section_at(300, 100, 40, 5), None, "under the last section");
    }

    #[test]
    fn a_popup_can_open_with_one_group_unfolded() {
        let open = unfolded(&tree(), Some("Clau"));
        assert_eq!(open, ["Claude".to_string()].into(), "the group whose name starts so, by its path");
        assert!(unfolded(&tree(), Some("Нет такого")).is_empty());
        assert!(unfolded(&tree(), None).is_empty());
    }

    #[test]
    fn submenus_are_closed_until_their_path_is_open() {
        let rows = flatten(&tree(), &HashSet::new(), &M);
        let names: Vec<_> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(names, ["one", "Claude", "", "two"]);
        assert!(matches!(&rows[1].kind, RowKind::Sub { open: false, path, .. } if path == "Claude"));
    }

    #[test]
    fn an_open_submenu_shows_its_items_one_level_in() {
        let open: HashSet<String> = ["Claude".to_string(), "Claude/Модель".to_string()].into();
        let rows = flatten(&tree(), &open, &M);
        let shown: Vec<_> = rows.iter().map(|r| (r.label.as_str(), r.depth)).collect();
        assert_eq!(shown, [("one", 0), ("Claude", 0), ("Модель", 1), ("sonnet", 2), ("effort", 1), ("", 0), ("two", 0)]);
        assert!(matches!(&rows[2].kind, RowKind::Sub { open: true, path, .. } if path == "Claude/Модель"));
    }

    fn installer() -> Vec<Entry> {
        vec![
            Entry::Field { label: "Программа".into(), value: "D:/Apps/Tutor".into(), command: T::Quit },
            Entry::Progress { label: "Модели: 3 / 40".into(), figure: "47%".into(), permille: 470, note: "1.5 из 3.2 ГБ".into(), moving: false },
            Entry::Stage { label: "Скачать программу".into(), phase: crate::model::Phase::Done, note: "166 МБ".into() },
            Entry::Stage { label: "Скачать модели".into(), phase: crate::model::Phase::Now, note: String::new() },
        ]
    }

    #[test]
    fn a_field_is_two_lines_the_bar_three_and_a_stage_one_compact() {
        let rows = flatten(&installer(), &HashSet::new(), &M);
        let tops: Vec<_> = rows.iter().map(|r| (r.top, r.height)).collect();
        assert_eq!(tops, [(6, 30 + 16 - 4), (48, 30 + 14 + 16), (108, 26), (134, 26)]);
        assert_eq!(rows[0].label, "D:/Apps/Tutor", "the value is the row's text, its name sits above it");
        assert!(matches!(&rows[0].kind, RowKind::Field { label, command: T::Quit } if label == "Программа"));
    }

    #[test]
    fn the_pointer_lights_a_field_but_not_the_bar_or_a_stage() {
        let rows = flatten(&installer(), &HashSet::new(), &M);
        assert_eq!(hit(&rows, &M, 20), Some(0));
        assert_eq!(hit(&rows, &M, 70), None, "the bar does nothing");
        assert_eq!(hit(&rows, &M, 120), None, "a stage does nothing");
    }

    #[test]
    fn the_width_holds_the_longest_line_of_a_row() {
        let rows = flatten(&installer(), &HashSet::new(), &M);
        let measure = |t: &str| t.chars().count() as i32 * 10;
        let (w, _) = size(&rows, &M, &measure);
        // the longest: «Скачать программу» and its note «166 МБ», an indent apart
        assert_eq!(w, 2 * 6 + 28 + 10 * ("Скачать программу".chars().count() as i32 + 6) + 16 + 24);
    }

    #[test]
    fn rows_are_stacked_below_the_padding_with_separators_thinner() {
        let rows = flatten(&tree(), &HashSet::new(), &M);
        let tops: Vec<_> = rows.iter().map(|r| (r.top, r.height)).collect();
        assert_eq!(tops, [(6, 30), (36, 30), (66, 9), (75, 30)]);
    }

    #[test]
    fn the_window_is_as_wide_as_the_longest_row_and_never_narrower_than_the_minimum() {
        let rows = flatten(&tree(), &HashSet::new(), &M);
        assert_eq!(size(&rows, &M, &|t| t.chars().count() as i32 * 8), (200, 6 + 30 + 30 + 9 + 30 + 6));
        let wide = size(&rows, &M, &|t| t.chars().count() as i32 * 100);
        assert_eq!(wide.0, 2 * 6 + 28 + 600 + 24, "padding, check column, the longest text, arrow column");
    }

    #[test]
    fn a_header_pushes_the_rows_down_and_the_window_longer() {
        let m = Metrics { head_h: 40, ..M };
        let rows = flatten(&tree(), &HashSet::new(), &m);
        assert_eq!(rows[0].top, 6 + 40, "below the header");
        assert_eq!(size(&rows, &m, &|_| 0).1, 6 + 40 + 30 + 30 + 9 + 30 + 6);
        assert_eq!(hit(&rows, &m, 20), None, "the header is not a row");
    }

    #[test]
    fn the_window_fades_in_fast_then_settles() {
        assert_eq!(fade_alpha(0.0), 0);
        assert_eq!(fade_alpha(FADE_MS), 255);
        assert_eq!(fade_alpha(FADE_MS * 5.0), 255);
        assert!(fade_alpha(FADE_MS / 2.0) > 200, "ease-out: most of it in the first half");
        let a: Vec<u8> = (0..=14).map(|i| fade_alpha(i as f32 * 10.0)).collect();
        assert!(a.windows(2).all(|w| w[0] <= w[1]), "never dims");
    }

    #[test]
    fn the_highlight_appears_in_place_then_glides_between_rows_and_fades_out() {
        let mut g = Glide::default();
        g.step(Some((100, 30)), 0.016);
        assert_eq!((g.top, g.height), (100.0, 30.0), "no flight from the corner");
        for _ in 0..100 {
            g.step(Some((100, 30)), 0.016);
        }
        assert!(g.shown > 0.99);
        g.step(Some((200, 30)), 0.016);
        assert!(g.top > 100.0 && g.top < 200.0, "on its way, not there yet");
        let mut frames = 0;
        while g.step(Some((200, 30)), 0.016) {
            frames += 1;
            assert!(frames < 200, "it settles");
        }
        assert!((g.top - 200.0).abs() < 1.0);
        while g.step(None, 0.016) {}
        assert!(g.shown <= 0.01, "faded out");
    }

    #[test]
    fn the_header_says_the_state_with_a_capital_and_without_the_name() {
        assert_eq!(status_line("Daimo: слушает, думает", "ru"), "Слушает, думает");
        assert_eq!(status_line("Daimo: выключен, F9 включает", "ru"), "Выключен, F9 включает");
        assert_eq!(status_line("Daimo: listening, thinking", "en"), "Listening, thinking");
        assert_eq!(status_line("", "ru"), "");
    }

    #[test]
    fn the_ring_is_laid_over_the_background_as_blue_green_red() {
        let bg = crate::theme::Rgb(10, 20, 30);
        let px = composite(&[200, 100, 50, 255, 200, 100, 50, 0], bg);
        assert_eq!(px, [50, 100, 200, 255, 30, 20, 10, 255], "opaque keeps its colour, clear shows the background");
        let half = composite(&[255, 255, 255, 128], crate::theme::Rgb(0, 0, 0));
        assert_eq!(half[0], 128);
    }

    #[test]
    fn a_click_finds_its_row_and_misses_separators_and_the_margins() {
        let rows = flatten(&tree(), &HashSet::new(), &M);
        assert_eq!(hit(&rows, &M, 40), Some(1));
        assert_eq!(hit(&rows, &M, 70), None, "separator");
        assert_eq!(hit(&rows, &M, 2), None, "top margin");
        assert_eq!(hit(&rows, &M, 500), None, "below");
    }

    fn volume(value: i32) -> Entry {
        Entry::Slider {
            label: "Громкость".into(),
            value,
            min: 0,
            max: 200,
            step: 10,
            slide: V::Volume,
        }
    }

    #[test]
    fn a_slider_row_is_its_name_over_a_track() {
        let rows = flatten(&[item("one"), volume(100)], &HashSet::new(), &M);
        assert_eq!((rows[1].top, rows[1].height), (36, 30 + 14), "a row of text and the track under it");
        assert!(matches!(rows[1].kind, RowKind::Slider { value: 100, min: 0, max: 200, step: 10, .. }));
        assert_eq!(hit(&rows, &M, 36 + 40), Some(1), "the track is part of its row");
    }

    #[test]
    fn the_track_runs_from_the_text_to_the_arrow_column() {
        let rows = flatten(&[volume(100)], &HashSet::new(), &M);
        assert_eq!(track(&rows[0], 300, &M), (6 + 28, 300 - 6 - 24));
    }

    #[test]
    fn a_place_on_the_track_is_a_value_in_whole_steps() {
        let span = (100, 300);
        assert_eq!(value_at(100, span, 0, 200, 10), 0);
        assert_eq!(value_at(300, span, 0, 200, 10), 200);
        assert_eq!(value_at(204, span, 0, 200, 10), 100, "the nearest step");
        assert_eq!(value_at(50, span, 0, 200, 10), 0, "left of the track: the least");
        assert_eq!(value_at(900, span, 0, 200, 10), 200, "right of it: the most");
        assert_eq!(value_at(200, span, -50, 100, 10), 30, "steps counted from the least: −50 + 8 × 10");
        assert_eq!(x_at(100, span, 0, 200), 200, "and back: the knob sits where its value is");
        assert_eq!(x_at(-50, span, -50, 100), 100);
    }

    #[test]
    fn a_dragged_value_stays_after_a_submenu_opens() {
        let mut e = vec![Entry::Sub { icon: None, label: "Голос".into(), items: vec![volume(100)] }];
        set_slider(&mut e, V::Volume, 150);
        let open: HashSet<String> = ["Голос".to_string()].into();
        assert!(matches!(flatten(&e, &open, &M)[1].kind, RowKind::Slider { value: 150, .. }));
    }

    #[test]
    fn every_window_opens_in_the_lower_right_corner_by_the_clock() {
        let work = (0, 0, 1920, 1040);
        assert_eq!(place(corner(work), (240, 300), work), (1680, 740));
    }

    /// A popup opened by a click in a window stands beside that click, one from the icon or from Daimo by the clock.
    #[test]
    fn a_popup_stands_beside_the_click_that_opened_it() {
        let work = (0, 0, 1920, 1040);
        assert_eq!(anchor(Opener::Pointer, (700, 400), work), (700, 400));
        assert_eq!(place(anchor(Opener::Pointer, (700, 400), work), (240, 300), work), (460, 400), "beside the «+», not by the clock");
        assert_eq!(anchor(Opener::Clock, (700, 400), work), corner(work));
    }

    #[test]
    fn the_window_opens_above_the_cursor_at_the_bottom_and_stays_on_screen() {
        let work = (0, 0, 1920, 1040);
        assert_eq!(place((1900, 1050), (240, 300), work), (1660, 740), "flush with the bottom of the work area");
        assert_eq!(place((100, 50), (240, 300), work), (0, 50));
        assert_eq!(place((1000, 500), (240, 300), work), (760, 500));
    }
}

#[cfg(test)]
mod page_tests {
    use super::*;
    use crate::model::Control;

    #[derive(Debug, Clone, PartialEq)]
    enum T {
        Pick(u8),
    }
    impl Act for T {
        fn closes_menu(&self) -> bool {
            false
        }
    }
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct V;
    impl Slide for V {
        type Act = T;
        fn text(&self, v: i32) -> String {
            format!("{v}%")
        }
        fn command(&self, v: i32) -> T {
            T::Pick(v as u8)
        }
    }
    type Entry = super::Entry<T, V>;

    const M: Metrics = Metrics { pad: 6, row_h: 30, sep_h: 9, indent: 16, gutter: 28, arrow: 24, min_w: 200, head_h: 0, slide_h: 14, line2: 16 };
    const W: i32 = 600;

    fn pick(label: &str, on: bool, n: u8) -> Entry {
        Entry::Item { label: label.into(), checked: Some(on), enabled: !on, command: (!on).then_some(T::Pick(n)), action: None }
    }
    fn setting(key: &str, control: Option<Control>, row: Entry) -> Entry {
        Entry::Setting { key: key.into(), about: format!("about {key}"), control, row: Box::new(row), buttons: Vec::new() }
    }
    fn group(label: &str, items: Vec<Entry>) -> Entry {
        Entry::Sub { label: label.into(), items, icon: None }
    }
    fn lay(entries: &[Entry], open: &[&str], dropped: Option<&str>, collapse_after: usize) -> Vec<Row<T, V>> {
        let open: HashSet<String> = open.iter().map(|s| s.to_string()).collect();
        let fold = Fold { open: &open, dropped, collapse_after };
        page(entries, &fold, W, &M, &PAGE, &|t| t.chars().count() as i32 * 10, &|t, w| 20 * (1 + t.chars().count() as i32 * 10 / w.max(1)))
    }
    fn kinds(rows: &[Row<T, V>]) -> Vec<(String, usize)> {
        rows.iter().map(|r| (r.label.clone(), r.depth)).collect()
    }

    /// A fact of memory just written is tinted: its key ends in «.fresh»; the other cards are not.
    #[test]
    fn a_fresh_memory_card_is_tinted() {
        let fact = |key: &str| Entry::Setting { key: key.into(), about: String::new(), control: None, row: Box::new(Entry::Item { label: "tea".into(), checked: None, enabled: true, command: None, action: None }), buttons: Vec::new() };
        let rows = lay(&[fact("memory.fact.fresh"), fact("memory.fact")], &[], None, 6);
        let tints: Vec<bool> = rows.iter().filter_map(|r| match r.kind { RowKind::Setting { tint, .. } => Some(tint), _ => None }).collect();
        assert_eq!(tints, [true, false]);
    }

    /// A setting is its name over a grey line, as tall as both, its control at the right end: a switch, a slider.
    #[test]
    fn a_setting_is_its_name_over_a_grey_line_with_its_control_at_the_right() {
        let echo = Entry::Item { label: "Echo".into(), checked: Some(true), enabled: true, command: Some(T::Pick(1)), action: None };
        let volume = Entry::Slider { label: "Volume".into(), value: 100, min: 0, max: 200, step: 1, slide: V };
        let rows = lay(&[setting("echo", Some(Control::Switch), echo), setting("volume", Some(Control::Slider), volume)], &[], None, 6);
        let right = W - PAGE.margin;
        assert_eq!((rows[0].top, rows[0].height), (M.pad, M.row_h + M.line2 + M.pad));
        assert!(matches!(&rows[0].kind, RowKind::Setting { about, control: Drawn::Switch { on: true, command: Some(T::Pick(1)), .. }, .. } if about == "about echo"));
        assert_eq!(rows[0].aside, (right - PAGE.switch.0, right));
        assert!(matches!(&rows[1].kind, RowKind::Setting { control: Drawn::Slider { value: 100, min: 0, max: 200, .. }, .. }));
        assert_eq!(rows[1].aside, (right - PAGE.figure - PAGE.track, right - PAGE.figure), "the track, its value right of it");
        assert_eq!(click(&rows[0], 10), Click::Send(T::Pick(1)), "a click anywhere on a switch's row flips it");
    }

    /// Buttons of a setting stand right beside its switch, left of it, each as wide as its words: a click on one sends
    /// its command, a click elsewhere flips the switch, a switch that cannot flip still has its buttons.
    #[test]
    fn the_buttons_of_a_setting_stand_beside_its_switch() {
        let mine = Entry::Item { label: "Only my voice".into(), checked: Some(false), enabled: false, command: None, action: None };
        let mut row = setting("speaker_check", Some(Control::Switch), mine);
        if let Entry::Setting { buttons, .. } = &mut row {
            *buttons = vec![("Record".into(), T::Pick(7)), ("Forget".into(), T::Pick(8))];
        }
        let rows = lay(&[row], &[], None, 6);
        let right = W - PAGE.margin;
        let RowKind::Setting { control: Drawn::Switch { buttons, .. }, .. } = &rows[0].kind else { panic!("{:?}", rows[0]) };
        let (forget, record) = (60 + 2 * PAGE.inner, 60 + 2 * PAGE.inner);
        let switch_left = right - PAGE.switch.0;
        assert_eq!(buttons.iter().map(|b| (b.label.as_str(), b.span)).collect::<Vec<_>>(), [
            ("Record", (switch_left - PAGE.inner - forget - record, switch_left - PAGE.inner - forget)),
            ("Forget", (switch_left - PAGE.inner - forget, switch_left - PAGE.inner)),
        ]);
        assert_eq!(rows[0].aside, (buttons[0].span.0, right), "the buttons and the switch");
        assert_eq!(click(&rows[0], buttons[0].span.0 + 2), Click::Send(T::Pick(7)));
        assert_eq!(click(&rows[0], buttons[1].span.1 - 2), Click::Send(T::Pick(8)));
        assert_eq!(click(&rows[0], 10), Click::Nothing, "the switch without a print does not flip");
        let menu = flatten(&lay_entry_with_buttons(), &HashSet::new(), &M);
        assert_eq!(menu.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["Only my voice", "Record", "Forget"], "a menu has its buttons as rows under it");
        assert!(matches!(&menu[1].kind, RowKind::Item { command: Some(T::Pick(7)), enabled: true, .. }));
    }

    fn lay_entry_with_buttons() -> Vec<Entry> {
        let mine = Entry::Item { label: "Only my voice".into(), checked: Some(false), enabled: false, command: None, action: None };
        let mut row = setting("speaker_check", Some(Control::Switch), mine);
        if let Entry::Setting { buttons, .. } = &mut row {
            *buttons = vec![("Record".into(), T::Pick(7)), ("Forget".into(), T::Pick(8))];
        }
        vec![row]
    }

    /// A group of the window is a header with its rows below it; it folds into a header that opens only when it has
    /// more rows than `collapse_after`.
    #[test]
    fn a_group_is_a_header_with_its_rows_below_and_folds_only_past_collapse_after() {
        let claude = || vec![group("Claude", vec![pick("a", false, 1), pick("b", false, 2), pick("c", true, 3)])];
        let rows = lay(&claude(), &[], None, 3);
        assert_eq!(kinds(&rows), [("Claude".into(), 0), ("a".into(), 0), ("b".into(), 0), ("c".into(), 0)]);
        assert!(matches!(&rows[0].kind, RowKind::Header { open: None, path } if path == "Claude"));
        assert_eq!(hit(&rows, &M, rows[0].top + 1), None, "a header that does not fold is no button");
        let rows = lay(&claude(), &[], None, 2);
        assert_eq!(kinds(&rows), [("Claude".to_string(), 0)], "folded: only its header");
        assert_eq!(click(&rows[0], 10), Click::Fold("Claude".into()));
        let rows = lay(&claude(), &["Claude"], None, 2);
        assert!(matches!(&rows[0].kind, RowKind::Header { open: Some(true), .. }));
        assert_eq!(rows.len(), 4, "opened: its rows below");
        let nested = vec![group("Voices", vec![group("CPU", vec![pick("x", false, 1)])])];
        assert_eq!(kinds(&lay(&nested, &[], None, 6)), [("Voices".into(), 0), ("CPU".into(), 0), ("x".into(), 1)], "a group in a group steps in");
    }

    /// A few fixed choices are segments side by side; a click picks the one under it.
    #[test]
    fn a_few_choices_are_segments_and_a_click_picks_the_one_under_it() {
        let theme = setting("theme", Some(Control::Segments), group("Theme", vec![pick("Auto", false, 1), pick("Dark", true, 2)]));
        let rows = lay(&[theme], &[], None, 6);
        let RowKind::Setting { control: Drawn::Segments(parts), .. } = &rows[0].kind else { panic!("{:?}", rows[0]) };
        let one = 40 + 2 * PAGE.inner;
        let right = W - PAGE.margin;
        assert_eq!(parts.iter().map(|p| (p.label.as_str(), p.on, p.span)).collect::<Vec<_>>(), [("Auto", false, (right - 2 * one, right - one)), ("Dark", true, (right - one, right))]);
        assert_eq!(rows[0].label, "Theme");
        assert_eq!(click(&rows[0], right - 2 * one + 3), Click::Send(T::Pick(1)));
        assert_eq!(click(&rows[0], right - 3), Click::Nothing, "the chosen one is not chosen again");
        assert_eq!(click(&rows[0], 30), Click::Nothing, "beside the segments");
    }

    /// Many choices drop down under their row: the row shows the one chosen, a click opens the list, a group of the
    /// list is a header in it.
    #[test]
    fn a_long_list_drops_down_under_its_row_and_shows_what_is_chosen() {
        let voice = || vec![setting("tts", Some(Control::Dropdown), group("Voice", vec![
            group("Online", vec![pick("Microsoft", false, 1)]),
            group("CPU", vec![pick("Baya", true, 2), pick("Aidar", false, 3)]),
        ]))];
        let rows = lay(&voice(), &[], None, 6);
        assert_eq!(rows.len(), 1);
        assert!(matches!(&rows[0].kind, RowKind::Setting { control: Drawn::Dropdown { now, path, open: false, .. }, .. } if now == "Baya" && path == "Voice"));
        assert_eq!(click(&rows[0], 10), Click::Drop("Voice".into()));
        let rows = lay(&voice(), &[], Some("Voice"), 1);
        assert_eq!(kinds(&rows), [("Voice".into(), 0), ("Online".into(), 1), ("Microsoft".into(), 2), ("CPU".into(), 1), ("Baya".into(), 2), ("Aidar".into(), 2)],
            "the list never folds: it was asked for");
        assert_eq!(click(&rows[5], 300), Click::Send(T::Pick(3)));
    }

    /// The folder of the person's modes opens from a sign beside the list of modes (author, 2026-12-07): a button with
    /// no words is a square with its sign, left of the list; a click on it sends its command, elsewhere the list drops.
    #[test]
    fn a_sign_beside_a_list_sends_its_command_and_the_rest_of_the_row_drops_the_list() {
        let mut mode = setting("mode", Some(Control::Dropdown), group("Mode", vec![pick("Assistant", true, 1), pick("English", false, 2)]));
        let Entry::Setting { buttons, .. } = &mut mode else { unreachable!() };
        buttons.push((String::new(), T::Pick(9)));
        let rows = lay(&[mode], &[], None, 6);
        let RowKind::Setting { control: Drawn::Dropdown { buttons, now, .. }, .. } = &rows[0].kind else { panic!("{:?}", rows[0].kind) };
        assert_eq!(now, "Assistant");
        let [sign] = &buttons[..] else { panic!("{buttons:?}") };
        assert_eq!(sign.span.1 - sign.span.0, M.row_h, "a sign alone is a square");
        assert!(sign.span.1 < rows[0].aside.1 - 2 * PAGE.inner, "left of the list");
        assert_eq!(rows[0].aside.0, sign.span.0, "the row's own part starts at the sign");
        assert_eq!(click(&rows[0], (sign.span.0 + sign.span.1) / 2), Click::Send(T::Pick(9)));
        assert_eq!(click(&rows[0], rows[0].aside.1 - 5), Click::Drop("Mode".into()));
        assert_eq!(click(&rows[0], 10), Click::Drop("Mode".into()));
    }

    /// An action is a button with its words at the right end: it sends the action, the rest of the row the row's own
    /// command (an assistant: sign in, or choose it).
    #[test]
    fn a_row_with_an_action_sends_it_from_its_button_and_its_own_command_elsewhere() {
        let claude = Entry::Item { label: "Claude".into(), checked: Some(false), enabled: true, command: Some(T::Pick(1)), action: Some(("Sign in".into(), T::Pick(2))) };
        let rows = lay(&[setting("claude", None, claude)], &[], None, 6);
        let right = W - PAGE.margin;
        assert_eq!(rows[0].aside, (right - 70 - 2 * PAGE.inner, right));
        assert_eq!(click(&rows[0], right - 5), Click::Send(T::Pick(2)));
        assert_eq!(click(&rows[0], 50), Click::Send(T::Pick(1)));
    }

    /// The lines between the rows replace the separators of a menu, and a text is as tall as its wrapped lines.
    #[test]
    fn separators_give_way_to_lines_and_a_text_wraps_to_its_height() {
        let rows = lay(&[pick("a", false, 1), Entry::Separator, Entry::Text { label: "x".repeat(100), icon: None }], &[], None, 6);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].height, 20 * 2 + 2 * M.pad, "{rows:?}");
    }

    /// The menu draws a setting as its row alone: one row for both, the description only in the window.
    #[test]
    fn the_menu_draws_a_setting_as_its_row_alone() {
        let row = group("Theme", vec![pick("Auto", false, 1)]);
        let open: HashSet<String> = ["Theme".to_string()].into();
        assert_eq!(flatten(&[setting("theme", Some(Control::Segments), row.clone())], &open, &M), flatten(&[row], &open, &M));
    }
}

#[cfg(test)]
mod main_window_tests {
    use super::*;

    /// The tabs of the bar at the top stand side by side from `left`, each as wide as its name and its room; a click
    /// finds the one under it.
    #[test]
    fn the_tabs_stand_side_by_side_and_a_click_finds_its_tab() {
        let spans = tab_spans(&["Chat", "Memory"], 20, 10, &|t| t.chars().count() as i32 * 10);
        assert_eq!(spans, [(20, 80), (80, 160)]);
        assert_eq!(tab_at(25, &spans), Some(0));
        assert_eq!(tab_at(159, &spans), Some(1));
        assert_eq!(tab_at(10, &spans), None);
        assert_eq!(tab_at(400, &spans), None);
    }

    /// Enter in the text field sends the line that was typed, through the same path as a spoken phrase; an empty one
    /// sends nothing.
    #[test]
    fn a_typed_line_is_sent_trimmed_and_an_empty_one_is_not() {
        assert_eq!(typed_line("  открой заметку \r\n"), Some("открой заметку".to_string()));
        assert_eq!(typed_line("   "), None);
        assert_eq!(typed_line(""), None);
    }

    /// The text field takes a band at the bottom of the page only on a tab that has one.
    #[test]
    fn the_text_field_takes_its_band_only_on_a_tab_with_one() {
        let m = METRICS;
        assert_eq!(input_band(false, &m), 0);
        assert_eq!(input_band(true, &m), 2 * m.row_h + 4 * m.pad, "the field, and the model under it");
    }
}

#[cfg(test)]
mod chat_column_tests {
    use super::*;
    use crate::model::{ChatSection, Icon, Section};

    type Sec = Section<u8, ()>;

    fn chat(id: &str, shown: bool) -> Sec {
        Section { id: id.into(), icon: Icon::Chat, label: id.into(), rows: Vec::new(), chat: Some(ChatSection { about: String::new(), open: Some(1), older: None, shown, band: Vec::new(), handoff: None, menu: None, voiced: false, voice: None }) }
    }

    /// The page follows the chat Daimo shows: the open one when the window opens, another once it is switched to. A
    /// chat just clicked stays on the page while the switch is on its way, and the list may move under it meanwhile.
    #[test]
    fn the_page_follows_the_shown_chat_and_keeps_a_clicked_one() {
        let list = vec![chat("a", false), chat("b", true), chat("c", false)];
        assert_eq!(follow(&list, "", None), (1, false), "opened at the shown one");
        assert_eq!(follow(&list, "c", Some("c")), (2, false), "clicked c, the switch is still on its way");
        let moved = vec![chat("c", true), chat("a", false), chat("b", false)];
        assert_eq!(follow(&moved, "c", Some("c")), (0, true), "c is shown now, wherever it moved: the wait is over");
        let settings: Vec<Sec> = vec![Section { id: "x".into(), icon: Icon::Gear, label: "x".into(), rows: Vec::new(), chat: None },
            Section { id: "y".into(), icon: Icon::Gear, label: "y".into(), rows: Vec::new(), chat: None }];
        assert_eq!(follow(&settings, "y", None), (1, false), "sections without chats keep the chosen one by its id");
    }

    /// The page of a chat opens at its last line and stays there as lines come; older lines put above keep the lines
    /// in view where they were.
    #[test]
    fn a_chat_page_stays_at_its_end_and_older_lines_do_not_move_the_view() {
        let view = 400;
        assert_eq!(chat_scroll(600, 1000, 1200, view, false), 800, "at the end: still at the end");
        assert_eq!(chat_scroll(100, 1000, 1500, view, true), 600, "older lines above: the same lines in view");
        assert_eq!(chat_scroll(100, 1000, 1200, view, false), 100, "read higher up: the view stays");
        assert_eq!(chat_scroll(0, 300, 350, view, false), 0, "shorter than the window: nothing to scroll");
    }

    /// A column of chats has two lines to an item (the title, and under it the day, the provider and the model) and
    /// scrolls when it is longer than the window.
    #[test]
    fn a_column_of_chats_has_two_lines_and_scrolls() {
        let m = METRICS;
        assert_eq!(nav_step(&m, false), m.row_h + m.pad);
        assert_eq!(nav_step(&m, true), m.row_h + m.line2 + m.pad);
        assert_eq!(column_scroll(-10, 30, 50, 100, 600), 0);
        assert_eq!(column_scroll(5000, 30, 50, 100, 600), 30 * 50 + 100 - 600, "never past the last chat");
        assert_eq!(column_scroll(40, 3, 50, 100, 600), 0, "all in view");
    }
}

#[cfg(test)]
mod countdown_tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn hovering_freezes_the_deadline_and_ring_until_the_pointer_leaves() {
        let start = Instant::now();
        let at = |second| start + Duration::from_secs(second);
        let mut clock = PopupClock::new(start);
        assert_eq!(clock.sample(at(2), true), at(2));
        assert_eq!(clock.sample(at(12), true), at(2));
        assert_eq!(clock.sample(at(15), false), at(2));
        assert_eq!(clock.sample(at(16), false), at(3));
    }

    /// A note with a time shows a ring that empties as its time runs out: full at the start, half at the half, none
    /// after the end; its arc starts at the top and goes clockwise.
    #[test]
    fn the_ring_of_a_timed_note_empties_with_its_time() {
        let total = Duration::from_secs(5);
        assert_eq!(left_share(Duration::ZERO, total), 1.0);
        assert!((left_share(Duration::from_millis(2500), total) - 0.5).abs() < 1e-6);
        assert_eq!(left_share(Duration::from_secs(9), total), 0.0);
        assert_eq!(left_share(Duration::ZERO, Duration::ZERO), 0.0);
        let arc = arc_points(100, 100, 10, 0.25, 8);
        assert_eq!(arc.first(), Some(&(100, 90)), "from the top");
        assert_eq!(arc.last(), Some(&(110, 100)), "a quarter: to the right, clockwise");
        assert!(arc_points(100, 100, 10, 0.0, 8).is_empty(), "no time left, no arc");
    }
}

#[cfg(test)]
mod scroll_tests {
    use super::*;

    #[test]
    fn the_actions_are_drawn_as_signs_and_only_their_corner_is_theirs() {
        let m = METRICS;
        assert!(on_action(300 - m.pad - 10, 300, &m), "the sign at the right end");
        assert!(!on_action(150, 300, &m), "the middle of the row chooses the assistant");
    }

    #[test]
    fn a_menu_taller_than_its_share_of_the_screen_stops_there_and_scrolls() {
        assert_eq!(view_height(400, 1000, 0.6), 400, "short: as tall as it is");
        assert_eq!(view_height(900, 1000, 0.6), 600, "tall: a little over half the screen");
        assert_eq!(clamp_scroll(-50, 900, 600), 0);
        assert_eq!(clamp_scroll(250, 900, 600), 250);
        assert_eq!(clamp_scroll(999, 900, 600), 300, "never past the last row");
        assert_eq!(clamp_scroll(80, 400, 400), 0, "nothing to scroll");
    }

    #[test]
    fn a_point_below_the_header_is_moved_by_the_scroll_and_the_header_stays() {
        let head = 62;
        assert_eq!(content_y(30, 120, head), 30, "the header does not scroll");
        assert_eq!(content_y(100, 120, head), 220);
    }
}

#[cfg(test)]
mod keep_tests {
    /// A popup kept open stays at a click elsewhere and at Escape until its own button, and the flag goes with it.
    #[test]
    fn a_kept_popup_stays_until_its_button_and_the_next_one_closes_as_usual() {
        super::keep_open(true);
        assert!(super::kept());
        super::forget_keep();
        assert!(!super::kept(), "a popup closed: the next one is not kept");
    }
}


#[cfg(test)]
mod hint_tests {
    use super::HintPlacement::*;

    #[test]
    fn a_hint_uses_the_work_area_edges_or_its_exact_frame() {
        let work = (-100, 40, 900, 740);
        assert_eq!(Top.position((300, 100), work, 10), (250, 50));
        assert_eq!(Bottom.position((300, 100), work, 10), (250, 630));
        assert_eq!(Right.position((300, 100), work, 10), (590, 340));
        assert_eq!(Left.position((300, 100), work, 10), (-90, 340));
        assert_eq!(Frame { x: -76, y: 53, width: 200, height: 90 }.position((300, 100), work, 10), (-76, 53));
    }

    /// The demo of 2026-12-06 (her words at 09:20): when the tabs of a hint came, the hint slid down; the window was
    /// placed with its tabs, so the row of tabs pushed the body under it. The body stands where it stood, with or
    /// without tabs, and the tabs grow above it: at the top there is always room for one row of them.
    #[test]
    fn the_tabs_of_a_hint_grow_above_its_body_which_stays() {
        let (work, row) = ((-100, 40, 900, 740), 24);
        for at in [Top, Bottom, Left, Right, Center] {
            let (x0, alone) = at.origin((300, 100), 0, row, work, 10);
            let (x1, tabbed) = at.origin((300, 100 + row), row, row, work, 10);
            assert_eq!((x0, alone), (x1, tabbed + row), "{at:?}: the body's top is the same");
        }
        assert_eq!(Top.origin((300, 124), 24, 24, work, 10), (250, 50), "the tabs take the room kept for them");
        assert_eq!(Frame { x: -76, y: 53, width: 200, height: 90 }.origin((300, 124), 24, 24, work, 10), (-76, 53), "an exact frame stays exact");
    }
}


#[cfg(test)]
mod choice_hit_tests {
    use super::*;

    #[test]
    fn only_the_visible_footer_buttons_receive_their_own_clicks() {
        let buttons = footer_spans(420, 12);
        assert_eq!(footer_button_at(30, buttons), Some(false));
        assert_eq!(footer_button_at(325, buttons), Some(true));
        assert_eq!(footer_button_at(210, buttons), None, "the space between the buttons");
        assert_eq!(footer_button_at(1, buttons), None, "the outer margin");
    }
}

#[cfg(test)]
mod message_tests {
    use super::*;
    use crate::model::{Card, Chip, CommandCard, Group, Piece, Token};

    #[derive(Debug, Clone, PartialEq)]
    struct T(u8);
    impl Act for T {
        fn closes_menu(&self) -> bool {
            false
        }
    }
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct V;
    impl Slide for V {
        type Act = T;
        fn text(&self, v: i32) -> String {
            v.to_string()
        }
        fn command(&self, _: i32) -> T {
            T(0)
        }
    }
    type Entry = super::Entry<T, V>;

    const M: Metrics = Metrics { pad: 6, row_h: 30, sep_h: 9, indent: 16, gutter: 28, arrow: 24, min_w: 200, head_h: 0, slide_h: 14, line2: 16 };
    const W: i32 = 600;

    fn lay(entries: &[Entry], open: &HashSet<String>) -> Vec<Row<T, V>> {
        let fold = Fold { open, dropped: None, collapse_after: 6 };
        page(entries, &fold, W, &M, &PAGE, &|t| t.chars().count() as i32 * 10, &|t, w| 20 * (1 + t.chars().count() as i32 * 10 / w.max(1)))
    }

    fn said() -> Entry {
        let chips = vec![
            Chip::text(Icon::Interface, "Экран · Obsidian · note.md:12".into(), "screen: file note.md, cursor line 12".into()),
            Chip::text(Icon::Log, "Префикс".into(), "Reminder: short".into()),
        ];
        Entry::Message { person: true, chips, pieces: vec![Piece::Text("поправь оси".into())] }
    }

    /// A narrow page keeps every chip inside it (Карина, 2026-12-05: with the window squeezed, the chips of a message
    /// went past its left edge): chips that do not fit go on the next line, each line at the right for the person and
    /// after the sign for a reply, and a chip wider than the whole line is cut to it. A wide page keeps one line.
    #[test]
    fn the_chips_of_a_message_wrap_inside_a_narrow_page() {
        let label = |i: usize| format!("Напоминание номер {i} · длинное");
        let chips: Vec<Chip> = (0..4).map(|i| Chip::text(Icon::Log, label(i), "full".into())).chain([Chip::text(Icon::Log, "x".repeat(80), "full".into())]).collect();
        let fold = Fold { open: &HashSet::new(), dropped: None, collapse_after: 6 };
        let measure = |t: &str| t.chars().count() as i32 * 10;
        let wrap = |t: &str, w: i32| 20 * (1 + t.chars().count() as i32 * 10 / w.max(1));
        for (person, width) in [(true, 320), (false, 320), (true, 1600)] {
            let entry = Entry::Message { person, chips: chips.clone(), pieces: vec![Piece::Text("а это?".into())] };
            let rows: Vec<Row<T, V>> = page(&[entry], &fold, width, &M, &PAGE, &measure, &wrap);
            let lines: Vec<&Vec<ChipRow>> = rows.iter().filter_map(|r| match &r.kind { RowKind::Chips { chips } => Some(chips), _ => None }).collect();
            let all: Vec<&ChipRow> = lines.iter().flat_map(|l| l.iter()).collect();
            assert_eq!(all.len(), chips.len(), "every chip shows");
            for c in &all {
                assert!(c.span.0 >= PAGE.margin && c.span.1 <= width - PAGE.margin && c.span.0 < c.span.1, "inside the page {width}: {:?}", c.span);
            }
            for line in &lines {
                assert!(line.windows(2).all(|w| w[0].span.1 <= w[1].span.0), "side by side on a line");
            }
            if width < 1000 {
                assert!(lines.len() > 1, "a narrow page wraps them");
            }
        }
    }

    /// The person's message is small chips over the main bubble of the words; a chip with a whole text is folded and
    /// a click on it shows the text under the chips, a second click folds it again.
    #[test]
    fn a_message_of_the_person_is_its_chips_over_the_bubble_of_its_words() {
        let rows = lay(&[said()], &HashSet::new());
        assert_eq!(rows.len(), 2, "{rows:?}");
        let RowKind::Chips { chips } = &rows[0].kind else { panic!("{:?}", rows[0]) };
        assert_eq!(chips.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["Экран · Obsidian · note.md:12", "Префикс"]);
        assert!(chips[0].span.1 <= chips[1].span.0, "side by side");
        assert!(chips.iter().all(|c| !c.open), "folded at first");
        assert!(matches!(rows[1].kind, RowKind::Bubble) && rows[1].label == "поправь оси");
        assert!(rows[1].height > rows[0].height, "the words are the main part");
        let right = W - PAGE.margin;
        assert_eq!(rows[1].aside.1, right, "the bubble of the person stands at the right");
        assert!(rows[1].aside.1 - rows[1].aside.0 < right - PAGE.margin, "as wide as its words");
        let Click::Fold(path) = click(&rows[0], (chips[1].span.0 + chips[1].span.1) / 2) else { panic!("a chip with a text folds") };
        let open: HashSet<String> = [path.clone()].into();
        let rows = lay(&[said()], &open);
        assert_eq!(rows.len(), 3);
        assert!(matches!(&rows[1].kind, RowKind::Text { icon: None, doing: false, fold: None }) && rows[1].label == "Reminder: short", "{:?}", rows[1]);
        let RowKind::Chips { chips } = &rows[0].kind else { panic!() };
        assert!(chips[1].open && !chips[0].open);
        assert_eq!(click(&rows[0], 1), Click::Nothing, "beside the chips");
    }

    /// An opened chip with a list shows it clean: one row a line with its grey note, the first lines and «ещё N» that
    /// shows the rest, then the cards of the commands it names; every chip folds again on a second click.
    #[test]
    fn an_opened_chip_shows_its_list_its_more_and_its_cards() {
        let card = CommandCard { name: "Перейти".into(), about: "открывает место".into(), syntax: Vec::new(), example: String::new(), args: Vec::new(), group: Group::Place };
        let chip = Chip {
            icon: Icon::Interface, label: "Окна · Obsidian".into(), full: Some("raw".into()),
            lines: vec![("note - Vault - Obsidian".into(), "0,0 768x830".into()), ("Daimo".into(), "10,10 1040x700".into()), ("cmd".into(), String::new())],
            first: 2, more: "ещё 1".into(), cards: vec![card.clone()],
        };
        let message = Entry::Message { person: true, chips: vec![chip], pieces: vec![Piece::Text("а это?".into())] };
        let rows = lay(&[message.clone()], &HashSet::new());
        let RowKind::Chips { chips } = &rows[0].kind else { panic!() };
        let Click::Fold(path) = click(&rows[0], (chips[0].span.0 + chips[0].span.1) / 2) else { panic!("it folds") };
        let rows = lay(&[message.clone()], &[path.clone()].into());
        let kinds: Vec<String> = rows.iter().map(|r| match &r.kind {
            RowKind::Line { note } => format!("{} | {note}", r.label),
            RowKind::More { .. } => format!("+ {}", r.label),
            RowKind::Command(c) => format!("card {}", c.name),
            RowKind::Chips { .. } => "chips".into(),
            RowKind::Bubble => "bubble".into(),
            other => format!("{other:?}"),
        }).collect();
        assert_eq!(kinds, ["chips", "note - Vault - Obsidian | 0,0 768x830", "Daimo | 10,10 1040x700", "+ ещё 1", "card Перейти", "bubble"], "no raw text, no brackets");
        let Click::Fold(more) = click(&rows[3], 10) else { panic!("«ещё 1» opens the rest") };
        let rows = lay(&[message], &[path, more].into());
        assert_eq!(rows.iter().filter(|r| matches!(r.kind, RowKind::Line { .. })).count(), 3);
        assert!(!rows.iter().any(|r| matches!(r.kind, RowKind::More { .. })));
    }

    /// A reply is its words and its cards in their order: the sign of the model at its start, each marker a card with
    /// its label and result, a click on a card opening what it names.
    #[test]
    fn a_reply_is_its_words_and_cards_and_a_card_opens_its_place() {
        let card = Card { icon: Icon::Terminal, label: "Запустить · cargo test".into(), result: Some("код 0".into()), group: Group::Daimo, command: Some(T(7)), ..Card::default() };
        let reply = Entry::Message { person: false, chips: Vec::new(), pieces: vec![Piece::Text("Запускаю.".into()), Piece::Card(card), Piece::Text("Прошло.".into())] };
        let rows = lay(&[reply], &HashSet::new());
        assert_eq!(rows.len(), 3, "{rows:?}");
        assert!(matches!(rows[0].kind, RowKind::Reply { lead: true }) && rows[0].label == "Запускаю.");
        assert!(matches!(&rows[1].kind, RowKind::Card { group: Group::Daimo, result: Some(r), .. } if r == "код 0") && rows[1].label == "Запустить · cargo test");
        assert!(matches!(rows[2].kind, RowKind::Reply { lead: false }));
        assert_eq!(click(&rows[1], 300), Click::Send(T(7)));
        assert!(lights(&rows[1].kind) && !lights(&rows[0].kind));
    }

    /// The head of a hint: tabs of equal width from the left, the cross at the right end; with no tabs only the cross.
    #[test]
    fn the_head_of_a_hint_is_its_tabs_and_a_cross() {
        let (tabs, cross) = head_spans(400, 10, 2, 20);
        assert_eq!(cross, (370, 390));
        assert_eq!(tabs, [(10, 190), (190, 370)]);
        assert_eq!(head_hit(380, 400, 10, 2, 20), Some(None), "the cross");
        assert_eq!(head_hit(200, 400, 10, 2, 20), Some(Some(1)), "the second tab");
        assert_eq!(head_hit(100, 400, 10, 0, 20), None, "no tabs: only the cross acts");
    }

    /// A tool under its name is folded: a click on the name shows its card with the grammar.
    #[test]
    fn a_tool_under_its_name_unfolds_its_card() {
        let grammar = CommandCard { name: "Поиск".into(), about: "ищет".into(), syntax: Vec::new(), example: String::new(), args: Vec::new(), group: Group::Daimo };
        let tool = Entry::Sub { label: "Поиск".into(), items: vec![Entry::Command(grammar)], icon: None };
        let rows = lay(&[tool.clone()], &HashSet::new());
        assert_eq!(rows.len(), 1, "folded: {rows:?}");
        let Click::Fold(path) = click(&rows[0], 10) else { panic!("the name folds") };
        let rows = lay(&[tool], &[path].into());
        assert!(rows.iter().any(|r| matches!(r.kind, RowKind::Command(_))), "the card shows");
    }

    /// A card of an action that opens nothing folds: a click shows the call in full and the grammar of its command
    /// under it, another click hides them.
    #[test]
    fn a_card_of_an_action_unfolds_its_call_and_grammar() {
        let grammar = CommandCard { name: "Поиск".into(), about: "ищет".into(), syntax: Vec::new(), example: String::new(), args: Vec::new(), group: Group::Own };
        let card = Card { icon: Icon::Search, label: "Поиск · tea".into(), result: Some("3 файла".into()), group: Group::Own, command: None, detail: Some("pattern: tea\n\na.md\nb.md\nc.md".into()), cards: vec![grammar], pending: false };
        let reply = Entry::Message { person: false, chips: Vec::new(), pieces: vec![Piece::Card(card)] };
        let rows = lay(&[reply.clone()], &HashSet::new());
        assert_eq!(rows.len(), 1, "folded: {rows:?}");
        assert!(lights(&rows[0].kind));
        let Click::Fold(path) = click(&rows[0], 300) else { panic!("a card without a command folds") };
        let rows = lay(&[reply], &[path].into());
        assert!(matches!(&rows[0].kind, RowKind::Card { fold: Some((_, true)), .. }));
        assert!(rows.iter().any(|r| r.label.contains("pattern: tea")), "the call in full");
        assert!(rows.iter().any(|r| matches!(&r.kind, RowKind::Command(c) if c.name == "Поиск")), "the grammar");
    }

    /// A command of the grammar is one card: its name, what it does, its marker in coloured parts, an example and a
    /// line for each argument; it is as tall as all of them.
    #[test]
    fn a_command_is_a_card_as_tall_as_its_lines() {
        let syntax = vec![(Token::Bracket, "[[".to_string()), (Token::Name, "read".into()), (Token::Sep, ": ".into()), (Token::Arg, "path".into()), (Token::Bracket, "]]".into())];
        let card = |args: Vec<(String, String)>| Entry::Command(CommandCard { name: "Прочитать".into(), about: "строки файла".into(), syntax: syntax.clone(), example: "[[read: a.rs]]".into(), args, group: Group::Daimo });
        let one = lay(&[card(vec![("path".into(), "файл".into())])], &HashSet::new());
        let three = lay(&[card(vec![("path".into(), "файл".into()), ("start".into(), "с какой строки".into()), ("count".into(), "сколько строк".into())])], &HashSet::new());
        assert!(matches!(&one[0].kind, RowKind::Command(c) if c.name == "Прочитать"));
        assert_eq!(three[0].height - one[0].height, 2 * M.line2, "a line for each argument");
    }

    /// The band at the bottom of a chat, as in the Claude app: the field takes the whole first line with the send
    /// arrow in its right end, no microphone in it; the buttons of the chat (the picker of the model) stand under it at
    /// the right, `gap` apart.
    #[test]
    fn the_band_of_a_chat_has_the_field_with_its_send_arrow_and_the_model_under_it() {
        let band = band_layout(100, 900, 40, &[150], 10, 0);
        assert_eq!(band, BandLayout {
            handoff: None, attach: (100, 140), field: (140, 860), send: (860, 900), detail: (100, 740), buttons: vec![(750, 900)],
        });
        assert_eq!(band_layout(100, 900, 40, &[100, 150], 10, 0).buttons, vec![(640, 740), (750, 900)]);
        assert_eq!(band_at(880, false, &band), Some(BandPart::Send), "the arrow sends");
        assert_eq!(band_at(500, false, &band), None, "the field is Windows' own");
        assert_eq!(band_at(760, true, &band), Some(BandPart::Button(0)), "the model under the field");
        assert_eq!(band_at(500, true, &band), None);
    }

    /// The app of the chat stands under its field right beside the model, the app on the left (interface-demo-task,
    /// item 5, author 2026-11-30): the field keeps its width, the staged image's words keep the left; a click there is
    /// the app's.
    #[test]
    fn the_app_of_a_chat_stands_under_its_field_beside_the_model() {
        let band = band_layout(100, 900, 40, &[150], 10, 120);
        assert_eq!(band.handoff, Some((620, 740)), "right left of the model, a gap apart");
        assert_eq!((band.attach, band.field, band.send), ((100, 140), (140, 860), (860, 900)), "the field keeps its width");
        assert_eq!(band.detail, (100, 610), "the image's words left of both");
        assert_eq!(band_at(650, true, &band), Some(BandPart::Handoff));
        assert_eq!(band_at(150, true, &band), None);
        assert_eq!(band_at(760, true, &band), Some(BandPart::Button(0)), "the model at the right");
        assert_eq!(band_at(150, false, &band), None, "the first line is the field's");
        assert_eq!(band_layout(100, 900, 40, &[150], 10, 0).handoff, None, "no app, no button");
    }

    #[test]
    fn chat_attachment_button_has_its_own_hit_area_beside_the_edit() {
        let band = band_layout(100, 900, 40, &[150], 10, 0);
        assert!(band_at(120, false, &band).is_some(), "the left end opens the image picker");
        assert!(band.field.0 >= 140, "the Windows edit leaves room for the attachment button");
        assert_eq!(band_at(120, true, &band), None);
    }

    /// The bar at the bottom of the column, as the user bar of Discord: the microphone and the voice each with its
    /// chevron right beside it, then the gear; a click on a chevron is the chevron's.
    #[test]
    fn the_bar_of_the_column_has_its_buttons_and_their_chevrons_from_the_left() {
        let spans = bar_spans(12, 32, 14, 6, &[true, true, false]);
        assert_eq!(spans, vec![((12, 44), Some((44, 58))), ((64, 96), Some((96, 110))), ((116, 148), None)]);
        assert_eq!(bar_at(20, &spans), Some((0, false)));
        assert_eq!(bar_at(50, &spans), Some((0, true)), "the chevron of the microphone");
        assert_eq!(bar_at(100, &spans), Some((1, true)));
        assert_eq!(bar_at(120, &spans), Some((2, false)), "the gear");
        assert_eq!(bar_at(60, &spans), None, "between two buttons");
    }

    /// A row of the column of chats: its microphone at the left, its «⋯» at the right end, the rest opens the chat;
    /// «Новый чат» has a row of its own above them (new_chat_tests).
    #[test]
    fn a_row_of_the_column_has_its_microphone_at_the_left_and_its_menu_at_the_right() {
        let m = METRICS;
        let w = 240;
        assert_eq!(row_part(m.pad * 2 + m.gutter / 2, w, &m), RowPart::Mic, "the sign of the row is its microphone");
        assert_eq!(row_part(w / 2, w, &m), RowPart::Row);
        assert_eq!(row_part(w - m.pad * 2 - m.arrow / 2, w, &m), RowPart::Menu, "«⋯» at the right end");
    }
}

/// While an action runs its card has three dots after its words, lit one after another (interface-demo-task,
/// «Действия и разрешения»): the row is a line of text with the dots, and the light runs from the first to the third.
#[cfg(test)]
mod doing_tests {
    use super::*;

    #[derive(Debug, Clone, PartialEq)]
    struct T;
    impl Act for T {
        fn closes_menu(&self) -> bool { false }
    }
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct V;
    impl Slide for V {
        type Act = T;
        fn command(&self, _: i32) -> T { T }
        fn text(&self, v: i32) -> String { v.to_string() }
    }

    #[test]
    fn a_running_action_is_a_line_with_three_dots_lit_in_turn() {
        let rows = flatten::<T, V>(&[Entry::Doing { label: "Правлю · a.rs".into(), icon: Some(Icon::Pencil), detail: String::new(), steps: vec![] }], &HashSet::new(), &METRICS);
        assert!(matches!(rows[0].kind, RowKind::Text { icon: Some(Icon::Pencil), doing: true, fold: None }), "{:?}", rows[0].kind);
        let lit = |t: f32| (0..3).map(|i| dot_light(t, i)).collect::<Vec<_>>();
        let first = lit(0.0);
        assert!(first[0] > first[1] + 0.5 && first[0] > first[2] + 0.5, "the first lit first: {first:?}");
        let later = lit(0.34);
        assert!(later[1] > later[0] && later[1] > later[2], "then the second: {later:?}");
        assert!((0..30).all(|n| (0..3).all(|i| (0.0..=1.0).contains(&dot_light(n as f32 * 0.07, i)))));
    }

    /// A connector's card folds its context (interface-demo-task, «Коннекторы»): folded, the service and its action
    /// with the dots; a click on it unfolds the context under it, as a submenu opens.
    #[test]
    fn a_connector_card_unfolds_its_context_under_it() {
        let card = [Entry::<T, V>::Doing { label: "Gmail · search emails".into(), icon: Some(Icon::Gmail), detail: "project update".into(), steps: vec![] }];
        let folded = flatten(&card, &HashSet::new(), &METRICS);
        assert_eq!(folded.len(), 1);
        assert!(matches!(&folded[0].kind, RowKind::Text { doing: true, fold: Some((path, false)), .. } if path == "Gmail · search emails"), "{:?}", folded[0].kind);
        let open: HashSet<String> = ["Gmail · search emails".to_string()].into();
        let unfolded = flatten(&card, &open, &METRICS);
        assert!(matches!(&unfolded[0].kind, RowKind::Text { fold: Some((_, true)), .. }));
        assert_eq!(unfolded[1].label, "project update");
        assert!(matches!(unfolded[1].kind, RowKind::Text { icon: None, doing: false, fold: None }));
    }

    /// A series of connector calls unfolds its steps under its line, stepped in: the done ones checked, the one going
    /// on with the moving dots. One step alone has nothing to unfold and no chevron.
    #[test]
    fn the_steps_of_a_connector_unfold_checked_and_the_current_one_moving() {
        let card = [Entry::<T, V>::Doing { label: "Заполняю таблицу".into(), icon: Some(Icon::Sheets), detail: String::new(),
            steps: vec![("Создал файл".into(), true), ("Заполняю таблицу · B2:I9".into(), false)] }];
        let folded = flatten(&card, &HashSet::new(), &METRICS);
        assert_eq!(folded.len(), 1);
        assert!(matches!(&folded[0].kind, RowKind::Text { doing: true, fold: Some((_, false)), .. }), "{:?}", folded[0].kind);
        let open: HashSet<String> = ["Заполняю таблицу".to_string()].into();
        let rows = flatten(&card, &open, &METRICS);
        assert_eq!(rows.len(), 3);
        assert!(matches!(rows[1].kind, RowKind::Text { icon: Some(Icon::Check), doing: false, fold: None }) && rows[1].depth == 1, "{:?}", rows[1]);
        assert!(matches!(rows[2].kind, RowKind::Text { icon: None, doing: true, fold: None }) && rows[2].depth == 1, "{:?}", rows[2]);
        let one = [Entry::<T, V>::Doing { label: "Создаю файл".into(), icon: Some(Icon::Drive), detail: String::new(), steps: vec![] }];
        assert!(matches!(flatten(&one, &HashSet::new(), &METRICS)[0].kind, RowKind::Text { doing: true, fold: None, .. }));
    }

    /// A memory card is one line with its sign; the whole fact unfolds under it, without the dots of an action.
    #[test]
    fn a_memory_card_folds_its_whole_fact() {
        let card = [Entry::<T, V>::Fold { label: "Память сохранена · tea".into(), icon: Some(Icon::Memory), detail: "tea at nine every day".into() }];
        let rows = flatten(&card, &["Память сохранена · tea".to_string()].into(), &METRICS);
        assert!(matches!(&rows[0].kind, RowKind::Text { icon: Some(Icon::Memory), doing: false, fold: Some((_, true)) }), "{:?}", rows[0].kind);
        assert_eq!(rows[1].label, "tea at nine every day");
    }
}

/// The main window has no title bar of Windows (interface-demo-task, item 4): its three buttons, minimise, maximise
/// and close, stand at the right end of its top; its edges resize it, its empty top moves it, and a maximised window
/// has no edges to drag.
#[cfg(test)]
mod frame_tests {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT, HTTOP, HTTOPLEFT};

    #[test]
    fn the_main_window_draws_its_own_frame() {
        assert_eq!(caption_spans(1000, 44), [(868, 912), (912, 956), (956, 1000)]);
        assert_eq!(caption_at(900, 10, 1000, 44, 36), Some(0), "minimise");
        assert_eq!(caption_at(990, 10, 1000, 44, 36), Some(2), "close in the corner");
        assert_eq!(caption_at(990, 40, 1000, 44, 36), None, "under the buttons");
        assert_eq!(caption_at(500, 10, 1000, 44, 36), None);
        let size = (1000, 700);
        assert_eq!(frame_hit(2, 2, size, 6, false, false), HTTOPLEFT);
        assert_eq!(frame_hit(500, 2, size, 6, true, false), HTTOP);
        assert_eq!(frame_hit(998, 698, size, 6, false, false), HTBOTTOMRIGHT);
        assert_eq!(frame_hit(2, 300, size, 6, false, false), HTLEFT);
        assert_eq!(frame_hit(500, 20, size, 6, true, false), HTCAPTION, "the empty top moves it");
        assert_eq!(frame_hit(500, 300, size, 6, false, false), HTCLIENT);
        assert_eq!(frame_hit(500, 2, size, 6, true, true), HTCAPTION, "maximised: no edge to drag");
        assert!(own_frame(MAIN_KIND) && own_frame(SETTINGS_KIND), "the settings window has the frame of the main window");
    }
}

/// «Новый чат» as in Codex (interface-demo-task, item 2): a row of its own under the name of the window, with its
/// sign and words, above the chats; the chats start under it, and a column without it keeps its old top.
#[cfg(test)]
mod new_chat_tests {
    use super::*;

    #[test]
    fn the_new_chat_is_a_row_under_the_name_above_the_chats() {
        let m = METRICS;
        let (a, b) = new_chat_span(&m);
        assert_eq!(a, m.pad + m.head_h);
        assert_eq!(b - a, m.row_h - m.pad, "lower than a chat, as in Codex");
        assert_eq!(column_top(&m, false), m.pad * 2 + m.head_h);
        assert_eq!(column_top(&m, true), column_top(&m, false) + b - a, "the chats start under it");
        assert!(column_top(&m, true) >= b);
    }
}

#[cfg(test)]
mod tab_tests {
    use super::*;

    #[derive(Debug, Clone, PartialEq)]
    struct T;
    impl Act for T {
        fn closes_menu(&self) -> bool {
            false
        }
    }
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct V;
    impl Slide for V {
        type Act = T;
        fn text(&self, v: i32) -> String {
            v.to_string()
        }
        fn command(&self, _: i32) -> T {
            T
        }
    }

    fn tabs() -> Vec<Tab<T, V>> {
        let sec = |id: &str| Section { id: id.into(), icon: Icon::Log, label: id.into(), rows: vec![Entry::Text { label: id.into(), icon: None }], chat: None };
        let chats: Vec<Section<T, V>> = (0..30).map(|i| sec(&format!("chat{i}"))).collect();
        vec![
            Tab { id: "chat".into(), label: "Чат".into(), sections: chats, input: Some("type".into()) },
            Tab { id: "commands".into(), label: "Команды".into(), sections: vec![sec("tools"), sec("settings")], input: None },
            Tab { id: "memory".into(), label: "Память".into(), sections: vec![sec("memory")], input: None },
        ]
    }

    fn nav() -> Nav<T, V> {
        let tabs = tabs();
        Nav {
            sections: tabs[0].sections.clone(), chosen: 0, hover: None, width: 240, client: (1040, 700), title: "Daimo".into(),
            title_font: null_mut(), group_font: null_mut(), refresh: Box::new(|| Window { title: String::new(), tabs: Vec::new(), add: None, bar: Vec::new() }),
            page: PAGE, collapse_after: 6, tabs, tab: 0, tab_spans: Vec::new(), add: None, bar: Vec::new(), hot: None, edit: null_mut(), edit_brush: null_mut(), attachment: Default::default(),
            send: None, scroll: 0, pending: None, older_asked: None, app: Vec::new(), app_w: Vec::new(), handoff: None, handoff_w: 0, frame: false, zoomed: false,
            sidebar: false, column: 240, resizing: false,
        }
    }

    /// A tab chosen in the bar shows its first section on the page and its column from the top: the column of the
    /// chats scrolled far down does not hide the one section of «Память» above the window.
    #[test]
    fn a_tab_is_chosen_with_its_first_section_at_the_top_of_its_column() {
        let mut n = nav();
        (n.chosen, n.scroll, n.hover) = (20, 900, Some(21));
        n.hot = Some(Hot::Bar(0, false));
        n.choose_tab(2);
        assert_eq!((n.tab, n.sections[0].id.as_str(), n.chosen), (2, "memory", 0));
        assert_eq!((n.scroll, n.hover, n.hot), (0, None, None), "the column starts at its top");
        n.choose_tab(9);
        assert_eq!(n.tab, 2, "a tab past the last is the last");
    }

    /// The button in the left corner of the top hides the column of the chats whole and shows it again at the width it
    /// had, as «Hide sidebar» of the Claude app (Карина, 2026-12-05). It stands in the same place either way: in the
    /// column before the name of the window, and with the column hidden at the left of the page, the tabs after it.
    #[test]
    fn the_column_hides_and_shows_again_by_its_button_in_the_corner() {
        let m = METRICS;
        let mut n = nav();
        n.sidebar = true;
        let (x0, y0, x1, y1) = sidebar_toggle(&m);
        assert!(0 < x0 && x1 < title_left(&m, true) && title_left(&m, true) < n.width, "in the corner, before the name");
        assert!(0 <= y0 && y1 <= m.pad + m.head_h, "in the top, where the name stands");
        assert_eq!(title_left(&m, false), m.pad * 3, "a window without the button keeps its name where it was");
        assert_eq!(n.tabs_left(&m), n.page.margin, "the column shown: the tabs where they were");
        n.toggle_column();
        assert_eq!(n.width, 0, "hidden whole");
        assert!(n.tabs_left(&m) >= x1, "the tabs after the button");
        n.toggle_column();
        assert_eq!(n.width, 240, "back at its width");
        n.width = 320;
        n.toggle_column();
        n.toggle_column();
        assert_eq!(n.width, 320, "back at the width it was dragged to");
    }

    /// The edge of the column is dragged to widen or narrow it (Карина, 2026-12-05): the pointer takes it a few pixels
    /// either side of the line; the width keeps between the narrowest column and the narrowest page; a hidden column
    /// has no edge.
    #[test]
    fn the_column_is_widened_by_dragging_its_edge() {
        let m = METRICS;
        assert!(on_column_edge(240, 240, &m) && on_column_edge(240 - m.pad / 2, 240, &m) && on_column_edge(240 + m.pad / 2, 240, &m));
        assert!(!on_column_edge(240 + 3 * m.pad, 240, &m) && !on_column_edge(200, 240, &m));
        assert!(!on_column_edge(0, 0, &m), "a hidden column has no edge");
        assert_eq!(column_dragged(400, 1040, 1.0), 400);
        assert_eq!(column_dragged(20, 1040, 1.0), NAV_MIN_W, "the narrowest column");
        assert_eq!(column_dragged(1000, 1040, 1.0), 1040 - PAGE_MIN_W, "the narrowest page");
        assert_eq!(column_dragged(20, 1040, 2.0), 2 * NAV_MIN_W, "at the window's scale");
    }

    /// The window is drawn again only when something on it changed: a highlight that has come to rest is no reason
    /// for a frame (the main window was repainted whole at every tick of 16 ms and flickered).
    #[test]
    fn a_frame_is_drawn_only_when_the_highlight_moved_visibly() {
        let still = Glide { top: 100.0, height: 30.0, shown: 1.0 };
        assert!(!frame_changed(&still, &Glide { top: 100.1, ..still }), "a tenth of a pixel is no change");
        assert!(frame_changed(&still, &Glide { top: 102.0, ..still }));
        assert!(frame_changed(&still, &Glide { shown: 0.9, ..still }), "a fade is a change");
        assert!(!frame_changed(&still, &still));
    }

    /// Only the rows inside the window are painted, into a buffer as tall as the window, not as the whole chat.
    #[test]
    fn only_the_rows_inside_the_window_are_painted() {
        assert!(shows(100, 30, 120, 400), "a row cut by the top edge");
        assert!(shows(390, 30, 120, 400), "a row cut by the bottom edge");
        assert!(!shows(0, 30, 120, 400) && !shows(400, 30, 120, 400) && !shows(10, 110, 120, 400));
    }

    /// The thumb of the scrollbar: where it stands and how long it is, a drag of it moves the page by the same
    /// share, and a click on the track above or below it turns a page.
    #[test]
    fn the_thumb_is_dragged_and_the_track_turns_pages() {
        // the page under a header of 50 px, a window down to 450 px, the page 2050 px tall: 2000 px of rows
        let (head, bottom, full, min_len) = (50, 450, 2050, 20);
        assert_eq!(thumb(head, bottom, full, 0, min_len), Some((50, 80)), "at the top, as long as the share of the window");
        assert_eq!(thumb(head, bottom, full, 1600, min_len), Some((370, 80)), "at the end it touches the bottom");
        assert_eq!(thumb(head, bottom, 400, 0, min_len), None, "a page that fits has no thumb");
        assert_eq!(thumb_scroll(370, head, bottom, full, 80), 1600, "the thumb at the bottom: the page at its end");
        assert_eq!(thumb_scroll(210, head, bottom, full, 80), 800, "half way: half the page");
        assert_eq!((thumb_scroll(0, head, bottom, full, 80), thumb_scroll(9999, head, bottom, full, 80)), (0, 1600), "held past the ends");
        let at = thumb(head, bottom, full, 800, min_len).unwrap();
        assert_eq!(track_page(60, at, 800, bottom - head, full - (bottom - head) - head), 400, "above the thumb: a page up");
        assert_eq!(track_page(440, at, 800, bottom - head, full - (bottom - head) - head), 1200, "below it: a page down");
        assert_eq!(track_page(at.0 + 5, at, 800, 400, 1600), 800, "on the thumb: no page");
    }

    /// The main window has the frame of Windows that resizes and maximises; a double click on its title maximises.
    #[test]
    fn the_main_window_resizes_and_maximises() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{WS_MAXIMIZEBOX, WS_THICKFRAME};
        assert_eq!(style_of(MAIN_KIND) & (WS_THICKFRAME | WS_MAXIMIZEBOX), WS_THICKFRAME | WS_MAXIMIZEBOX);
        assert_eq!(client_of((700 << 16) | 1200), (1200, 700), "the new size of the inside from WM_SIZE");
    }
}

#[cfg(test)]
mod stale_pointer_tests {
    use super::*;

    #[derive(Debug, Clone, PartialEq)]
    struct T;
    impl Act for T {
        fn closes_menu(&self) -> bool {
            false
        }
    }
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct V;
    impl Slide for V {
        type Act = T;
        fn text(&self, v: i32) -> String {
            v.to_string()
        }
        fn command(&self, _: i32) -> T {
            T
        }
    }

    fn rows(n: usize) -> Vec<Entry<T, V>> {
        (0..n).map(|i| Entry::Text { label: format!("row {i}"), icon: None }).collect()
    }

    /// A window of rows as a window of the settings has it, its fonts those of the system.
    fn window(entries: Vec<Entry<T, V>>) -> State<T, V> {
        let (tx, _) = tokio::sync::mpsc::unbounded_channel();
        let sections = vec![Section { id: "long".into(), icon: Icon::Log, label: "long".into(), rows: entries.clone(), chat: None }];
        let tabs = vec![Tab { id: String::new(), label: String::new(), sections: sections.clone(), input: None }];
        let nav = Nav {
            sections, chosen: 0, hover: None, width: 240, client: (860, 620), title: "Daimo".into(), title_font: null_mut(), group_font: null_mut(),
            refresh: Box::new(|| Window { title: String::new(), tabs: Vec::new(), add: None, bar: Vec::new() }), page: PAGE, collapse_after: 6, tabs, tab: 0,
            tab_spans: Vec::new(), add: None, bar: Vec::new(), hot: None, edit: null_mut(), edit_brush: null_mut(), attachment: Default::default(), send: None, scroll: 0, pending: None,
            older_asked: None, app: Vec::new(), app_w: Vec::new(), handoff: None, handoff_w: 0, frame: false, zoomed: false,
            sidebar: false, column: 240, resizing: false,
        };
        let palette = crate::theme::Palette::from_colors(&crate::theme::Colors::new());
        let mut s = State {
            entries, rows: Vec::new(), open: HashSet::new(), hover: None, footer_hover: None, palette, metrics: METRICS, scale: 1.0,
            font: null_mut(), small: null_mut(), tx, size: (0, 0), cursor: (0, 0), work: (0, 0, 1920, 1080), glide: Glide::default(),
            status: Box::new(|| unreachable!("no ring")), ring: crate::tray::Animator::default(), key: None, icon: Vec::new(), icon_px: 0,
            status_text: String::new(), locale: String::new(), subtitle: String::new(), born: Instant::now(), last: Instant::now(), alpha: 255,
            layered: false, drag: None, refresh: None, every: std::time::Duration::from_secs(1), refreshed: Instant::now(), scroll: 0, max_share: 1.0,
            title: None, timed: None, clock: PopupClock::new(Instant::now()), hint: None, nav: Some(nav), dropped: None, pointer: 0, painted: Glide::default(), dirty: true,
            thumb_grab: None,
        };
        relayout(&mut s);
        s
    }

    #[test]
    fn a_long_popup_thumb_reaches_the_last_row_and_releases() {
        let mut s = window(rows(100));
        s.nav = None;
        s.max_share = 0.5;
        relayout(&mut s);
        let bar = s.scrollbar(ScrollPane::Page).unwrap();
        let (top, _) = bar.position(s.metrics.row_h).unwrap();
        let x = bar.edge - s.scroll_thickness() - 1;
        POPUP.with(|slot| *slot.borrow_mut() = Some(Box::new(s)));
        assert!(thumb_mouse::<T, V>(&POPUP, WM_LBUTTONDOWN, x, top));
        assert!(thumb_mouse::<T, V>(&POPUP, WM_MOUSEMOVE, x + 50, bar.bottom + 50));
        assert!(thumb_mouse::<T, V>(&POPUP, WM_LBUTTONUP, x + 50, bar.bottom + 50));
        POPUP.with(|slot| {
            let s = slot.borrow_mut().take().unwrap().downcast::<State<T, V>>().ok().unwrap();
            assert_eq!(s.scroll, bar.full - bar.bottom);
            assert!(s.thumb_grab.is_none());
        });
    }

    /// The pointer left the settings window over a low row of a long page; a chevron of the main window then shows a
    /// short section in it. Its next frame must not look for that row (an index past the rows aborted Daimo inside
    /// the window procedure, 2026-11-29 08:38).
    #[test]
    fn a_shorter_page_keeps_no_pointer_or_drag_of_the_longer_one() {
        let mut s = window(rows(20));
        (s.hover, s.drag) = (Some(15), Some(12));
        s.entries = rows(2);
        relayout(&mut s);
        tick(&mut s);
        assert_eq!((s.hover, s.drag), (None, None), "the rows under them are gone");
        let mut s = window(rows(20));
        s.hover = Some(1);
        s.entries = rows(2);
        relayout(&mut s);
        assert_eq!(s.hover, Some(1), "a row that is still there stays lit");
    }

    /// A panic in a window procedure is answered by Windows' own answer instead of ending Daimo.
    #[test]
    fn a_panic_inside_a_window_procedure_is_caught_at_its_edge() {
        assert_eq!(guarded(|| panic!("a row past the end"), || 7), 7);
        assert_eq!(guarded(|| 3, || 7), 3);
    }
}
