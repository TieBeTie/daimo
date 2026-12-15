//! What a menu of the tutor is made of, whoever builds it (the tutor's own menu, the installer): its rows and what a
//! click on them sends. The program says what its commands are; the popup only draws them and sends them back.

/// A command a row sends: the program's own type.
pub trait Act: Clone + PartialEq + std::fmt::Debug + 'static {
    /// Whether a click on it closes the popup: what opens a window of its own or ends the program does; a choice keeps
    /// the menu open, so that it is seen checked at once.
    fn closes_menu(&self) -> bool;
    /// Keep the foreground menu until the receiver has shown the requested window.
    fn opens_window(&self) -> bool {
        false
    }
    /// The sign an action at the right end of a row is drawn with.
    fn icon(&self) -> Icon {
        Icon::Plus
    }
    /// Whether its icon stands at the left of the row, in the column of the checks, instead of at the right end: what
    /// the row is not yet (a program to install) leads it, where a choice would show its check.
    fn leads(&self) -> bool {
        false
    }
}

/// What a slider moves: it says its value in words and makes the command for a value.
pub trait Slide: Clone + Copy + PartialEq + std::fmt::Debug + 'static {
    type Act: Act;
    fn text(&self, value: i32) -> String;
    fn command(&self, value: i32) -> Self::Act;
}

/// The signs of the rows and the sections: Lucide icons (icons.rs), drawn in the ink of the menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Icon {
    /// install a missing program, add one's own model
    #[default]
    Plus,
    SignIn,
    SignOut,
    /// change a value: a folder, a path
    Pencil,
    /// the corner of the screen with the clock, where the icon of Daimo stands
    Clock,
    /// the microphone
    Mic,
    /// a tour: a path with its stops
    Path,
    /// install: an arrow down into a tray
    Download,
    /// waiting: three dots
    Wait,
    /// the mode: a person, head and shoulders
    Person,
    /// the model Daimo thinks with: a brain, two halves with folds
    Brain,
    /// the microphone side: an ear
    Ear,
    /// the voice side: a mouth
    Mouth,
    /// the settings: a gear
    Gear,
    /// the log: a page with lines of text
    Log,
    /// reading: an open book
    Book,
    Gmail,
    Calendar,
    Drive,
    Docs,
    Sheets,
    Premiere,
    /// delete: a bin with its lid
    Trash,
    /// the interface: language and theme (a screen)
    Interface,
    /// feedback and debugging (a speech bubble)
    Feedback,
    /// the chat of the model (a round bubble)
    Chat,
    /// quit
    Power,
    /// the local models on the card, loaded and unloaded by F9 (a chip)
    Chip,
    /// open in another app: a square with an arrow out of it
    External,
    /// a search: a magnifying glass
    Search,
    /// a command run: a terminal prompt
    Terminal,
    /// a tool of the assistant itself: a wrench
    Wrench,
    /// a branch of a chat, made in another model (git-branch)
    Branch,
    /// send the typed line, as the arrow of the field of the Claude app (corner-down-left)
    Send,
    Paperclip,
    /// a step done: a check mark
    Check,
    /// Daimo's voice output, on and off (headphones, headphone-off)
    Headphones,
    HeadphonesOff,
    /// the microphone closed (mic-off)
    MicOff,
    /// a small arrow that opens what belongs to the button beside it (chevron-down)
    Chevron,
    /// a fact kept in memory (bookmark), drawn in the colour of memory
    Memory,
    /// hide and show the column of the main window (panel-left), as «Hide sidebar» of the Claude app
    Sidebar,
    /// open a folder in the file manager (folder-open): the folder of the person's modes
    Folder,
    /// what finds where to click on the screen (eye)
    Eye,
}

/// Whose a part of a message is, for its colour: a tool of Daimo (the accent), a tool of the assistant itself (grey),
/// a move or a setting of Daimo (`place` of the palette, a third muted colour).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Daimo,
    Own,
    Place,
}

/// A small muted part above a message: an icon and a short label («Экран · Obsidian · note.md:12», «Напоминание»).
/// A click shows what it holds under it, folded at first: its `lines` as a clean list (the words, and a grey note at
/// their right: a window and where it stands), the first `first` of them with `more` («ещё 12») for the rest, then its
/// `cards` (the commands it names, as the tab «Команды» shows them); `full`, the whole text, when it has neither.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Chip {
    pub icon: Icon,
    pub label: String,
    pub full: Option<String>,
    pub lines: Vec<(String, String)>,
    pub first: usize,
    pub more: String,
    pub cards: Vec<CommandCard>,
}

impl Chip {
    /// A chip that folds a text.
    pub fn text(icon: Icon, label: String, full: String) -> Self {
        Chip { icon, label, full: Some(full), ..Chip::default() }
    }
}

/// A marker or a tool call inside a reply: its icon, a human label («Открыть · note.md:12»), its result when it is
/// known, its group and what a click on it opens.
/// `detail` and `cards` fold under a card that opens nothing: the call in full with its output, and the grammar of
/// its command.
#[derive(Debug, Clone, PartialEq)]
pub struct Card<C> {
    pub icon: Icon,
    pub label: String,
    pub result: Option<String>,
    pub pending: bool,
    pub group: Group,
    pub command: Option<C>,
    pub detail: Option<String>,
    pub cards: Vec<CommandCard>,
}

impl<C> Default for Card<C> {
    fn default() -> Self {
        Card { icon: Icon::Wrench, label: String::new(), result: None, pending: false, group: Group::Own, command: None, detail: None, cards: Vec::new() }
    }
}

/// A piece of a message: words, or a card in their flow.
#[derive(Debug, Clone, PartialEq)]
pub enum Piece<C> {
    Text(String),
    Card(Card<C>),
}

/// The part of a marker's syntax a piece of it is, for its colour: the brackets, the name, an argument, a separator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Token {
    Bracket,
    Name,
    Arg,
    Sep,
}

/// A command of the grammar as a card of the tab «Команды»: its human name, one line of what it does, its marker
/// as coloured pieces, an example, its arguments with plain words, and its group.
#[derive(Debug, Clone, PartialEq)]
pub struct CommandCard {
    pub name: String,
    pub about: String,
    pub syntax: Vec<(Token, String)>,
    pub example: String,
    pub args: Vec<(String, String)>,
    pub group: Group,
}

/// Where a stage of a work stands: done, under way, still to come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Done,
    Now,
    Later,
}

/// What the window «Параметры» draws at the right end of a setting, by the kind of its value (the schema of `[[set]]`
/// in the app's settings.rs decides it): a switch for on and off, segments for a few fixed choices, a list that drops
/// down for many, a slider with its value for a range, the value and a pencil for words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    Switch,
    Segments,
    Dropdown,
    Slider,
    Field,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Entry<C, S> {
    /// `row` as a setting of the window «Параметры»: `key` names it (a key ending in «.fresh» is a fact of memory just
    /// written or removed, its card tinted with the colour of memory), `about` is the grey line under its name, `control`
    /// what stands at its right end (None: the row's own action as a button). `buttons`: words and commands drawn
    /// right beside the control, left of it («Записать мой голос» beside «Только мой голос»). A menu draws `row` alone,
    /// so one row serves both.
    Setting { key: String, about: String, control: Option<Control>, row: Box<Entry<C, S>>, buttons: Vec<(String, C)> },
    /// `action`: a sign at the right end of the row with its own command (install, sign in, sign out)
    Item { label: String, checked: Option<bool>, enabled: bool, command: Option<C>, action: Option<(String, C)> },
    /// `icon`: a sign at its left, in the column of the checks (the mode, the brain, the ears, the mouth)
    Sub { label: String, items: Vec<Entry<C, S>>, icon: Option<Icon> },
    /// a value dragged between `min` and `max` in steps of `step`; let go, it sends `slide.command(value)`
    Slider { label: String, value: i32, min: i32, max: i32, step: i32, slide: S },
    /// a value the person may change: its name small and dim above it, a pencil at the right end; a click sends `command`
    Field { label: String, value: String, command: C },
    /// how far a work has come, `permille` of 1000: its name and `figure` above a bar, `note` dim under it; touches nothing
    /// `moving`: the glint runs along the part done while the work goes on, and stands still in a pause
    Progress { label: String, figure: String, permille: u16, note: String, moving: bool },
    /// a stage of a work in order, with its sign (a check, a dot, an empty ring) and a dim `note` at the right end;
    /// stages that follow each other are joined by a line, as a path
    Stage { label: String, phase: Phase, note: String },
    /// a line of words with an icon at its left, in the column of the checks: tells, does nothing
    Note { label: String, icon: Icon },
    /// A multiline display row for a hint.
    Text { label: String, icon: Option<Icon> },
    /// an action going on: its words with its sign, three dots after them lit one after another until it ends;
    /// `detail`: its context, folded under it until a click (empty: nothing to unfold); `steps`: the steps of a series
    /// of calls, each with whether it is done, folded under it stepped in (the last not done has the dots)
    Doing { label: String, icon: Option<Icon>, detail: String, steps: Vec<(String, bool)> },
    /// a line of words with its sign in one row, `detail` folded under it until a click (the whole fact of a memory
    /// card)
    Fold { label: String, icon: Option<Icon>, detail: String },
    Choice { label: String, command: C },
    /// a message of a chat by its parts: the chips above it, then its pieces. `person`: the person's words as the main
    /// bubble; else a reply with its cards
    Message { person: bool, chips: Vec<Chip>, pieces: Vec<Piece<C>> },
    /// a command of the grammar as a card
    Command(CommandCard),
    HintFooter { secondary: (String, C), primary: (String, C) },
    /// the head of a hint: its tabs by priority (name, whether shown now, the command that shows it), none when the
    /// hint holds one thing, and the small cross that closes the one shown
    HintTabs { tabs: Vec<(String, bool, C)>, close: C },
    Separator,
}

/// A tab of a window of columns: its name in the bar at the top, its sections in the column at the left and their
/// pages. `input`: the grey words of the empty text field at the bottom of its page; None: it has no field.
#[derive(Debug, Clone, PartialEq)]
pub struct Tab<C, S> {
    pub id: String,
    pub label: String,
    pub sections: Vec<Section<C, S>>,
    pub input: Option<String>,
}

/// A window of a column and a page, the settings window and the main window alike: its name, its tabs (the settings
/// window has one, without a bar), the plus beside its name (a new chat), and at the bottom of the column its bar of
/// buttons, as the user bar of Discord without the name of the account.
#[derive(Debug, Clone, PartialEq)]
pub struct Window<C, S> {
    pub title: String,
    pub tabs: Vec<Tab<C, S>>,
    pub add: Option<C>,
    pub bar: Vec<BarButton<C>>,
}

/// A button of the bar at the bottom of the column: its sign, whether what it switches is on (the microphone, the
/// voice of Daimo), its command, and the command of the small chevron beside it (its section of the settings).
#[derive(Debug, Clone, PartialEq)]
pub struct BarButton<C> {
    pub icon: Icon,
    pub on: bool,
    pub command: C,
    pub more: Option<C>,
}

/// A section of the settings window: its sign and name in the narrow column at the left, and its rows at the right,
/// the same rows as a menu's, so a row moves between the menu and the window unchanged.
#[derive(Debug, Clone, PartialEq)]
pub struct Section<C, S> {
    pub id: String,
    pub icon: Icon,
    pub label: String,
    pub rows: Vec<Entry<C, S>>,
    /// a chat of the main window's column; None for a section of the settings
    pub chat: Option<ChatSection<C>>,
}

/// A chat in the column of the main window: the grey line under its title (its day, provider and model), the command
/// a click on it sends (none for the one shown now), the command that asks for its older lines when the page is
/// scrolled up past its first row, whether Daimo shows it now (the page follows it), and the buttons under its field.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatSection<C> {
    pub about: String,
    pub open: Option<C>,
    pub older: Option<C>,
    pub shown: bool,
    /// the buttons under the text field at its right while this chat is on the page: the picker of its model. Each
    /// is drawn with the sign of its command (Act::icon)
    pub band: Vec<(String, C)>,
    /// left of the text field while this chat is on the page: the button that opens it in the app of its provider
    /// («Открыть в Claude Code», «Открыть в Codex»); none for the own model
    pub handoff: Option<(String, C)>,
    /// the «⋯» of its row under the pointer: its menu (voice, branches, its app, delete)
    pub menu: Option<C>,
    /// the microphone at the left of its row: lit for the voice chat, dim on the others under the pointer, whose
    /// click moves the voice to it (`voice`)
    pub voiced: bool,
    pub voice: Option<C>,
}
