//! The installer as the tutor itself: the tutor's icon by the clock and the tutor's own menu (trayui), whose rows are
//! the installation. A click on the icon opens the menu, as with the tutor; while the files come the ring turns as
//! the tutor's does while it loads and its core breathes blue; when it is done the core is green, «Готово» ends the
//! installer and the real tutor stands by the clock in its place.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use trayui::model::{Act, Entry, Icon as Sign, Phase, Slide};
use trayui::tray::{self, Animator, Core, Ring};
use windows_sys::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, PostQuitMessage, SetTimer, TranslateMessage, MSG, WM_TIMER};

use crate::ui::{Shared, Start};
use crate::wizard::{Mark, Stage, Step, STAGES};

/// What a row of the installer's menu does.
#[derive(Debug, Clone, PartialEq)]
pub enum Cmd {
    ChooseFolder,
    ChooseNotes,
    /// the checkbox «Ярлык на рабочем столе» before «Установить»
    ToggleDesktop,
    Install,
    /// before the installation, or after it stopped: nothing more is done
    Cancel,
    /// the installation is done: the installer ends, the tutor already runs
    Finish,
    /// the bar of the progress was touched: nothing happens
    Nothing,
    /// the greeting by the clock was read: the menu of the installation opens
    Open,
    /// a small note was read: it goes, nothing else happens
    Dismiss,
    /// the download waits, and goes on
    Pause,
    Resume,
    /// «Остановить»: asks first; «Да, остановить» stops and the installer ends, «Нет, продолжить» goes on
    AskStop,
    Stop,
    KeepGoing,
}

impl Act for Cmd {
    fn closes_menu(&self) -> bool {
        // a folder dialog opens over it, or the installer ends; Install keeps it open to watch the progress
        !matches!(self, Cmd::Install | Cmd::ToggleDesktop | Cmd::Nothing | Cmd::Pause | Cmd::Resume | Cmd::AskStop | Cmd::KeepGoing)
    }
}

/// The bar of the progress, drawn as a slider of the tutor's menu that moves nothing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bar;

impl Slide for Bar {
    type Act = Cmd;
    fn text(&self, value: i32) -> String {
        format!("{value}%")
    }
    fn command(&self, _: i32) -> Cmd {
        Cmd::Nothing
    }
}

/// What the menu shows, read from the installation.
#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub step: Step,
    pub program: String,
    pub notes: String,
    pub stage: Stage,
    /// the model being fetched, by the name of its file (empty: none yet)
    pub file: String,
    /// models fetched of models to fetch (0 of 0: not known yet)
    pub models: (usize, usize),
    /// «24 из 166 МБ · 8.0 МБ/с · ещё 18 с»
    pub transfer: String,
    pub permille: u16,
    pub error: Option<String>,
    pub russian: bool,
    /// the download waits for «Продолжить»
    pub paused: bool,
    /// «Остановить» was pressed: the menu asks whether really
    pub asking_stop: bool,
    /// a shortcut on the desktop besides the one in Start (the checkbox, on unless unticked)
    pub desktop: bool,
}

fn item(label: String, command: Option<Cmd>) -> Entry<Cmd, Bar> {
    Entry::Item { label, checked: None, enabled: command.is_some(), command, action: None }
}

/// The four stages as a path: done, the one under way, those to come, each with what is known of it.
fn stages(v: &View, all_done: bool) -> Vec<Entry<Cmd, Bar>> {
    let names = if v.russian {
        ["Скачать программу", "Распаковать", "Скачать модели", "Сделать ярлык"]
    } else {
        ["Download the program", "Unpack it", "Fetch the models", "Make the shortcut"]
    };
    STAGES
        .iter()
        .zip(names)
        .map(|(st, name)| {
            let phase = match (all_done, crate::wizard::mark_of(v.stage, *st)) {
                (true, _) | (_, Mark::Done) => Phase::Done,
                (_, Mark::Now) => Phase::Now,
                (_, Mark::Later) => Phase::Later,
            };
            let note = match (st, v.models) {
                (Stage::Models, (n, total)) if total > 0 => format!("{} / {total}", if all_done { total } else { n }),
                _ => String::new(),
            };
            Entry::Stage { label: name.into(), phase, note }
        })
        .collect()
}

/// The rows of the menu for a moment of the installation.
pub fn entries(v: &View) -> Vec<Entry<Cmd, Bar>> {
    let ru = v.russian;
    let t = |r: &str, e: &str| if ru { r.to_string() } else { e.to_string() };
    match (v.step, &v.error) {
        (Step::Fetching, Some(e)) => {
            let mut out = stages(v, false);
            out.extend([
                Entry::Separator,
                item(t("Установка остановилась:", "The installation stopped:"), None),
                item(e.clone(), None),
                Entry::Separator,
                item(t("Закрыть", "Close"), Some(Cmd::Cancel)),
            ]);
            out
        }
        (Step::Fetching, None) => {
            // the stage in words: the file the installation names is the one just finished, not the one coming
            let label = match v.stage {
                Stage::Download => t("Скачиваю программу", "Downloading the program"),
                Stage::Unpack => t("Распаковываю", "Unpacking"),
                Stage::Models => t("Скачиваю модели", "Fetching the models"),
                Stage::Shortcut => t("Делаю ярлык", "Making the shortcut"),
            };
            let label = if v.paused { t("Пауза", "Paused") } else { label };
            let figure = format!("{}%", (v.permille + 5) / 10);
            let mut out = vec![Entry::Progress { label, figure, permille: v.permille, note: v.transfer.clone(), moving: !v.paused }, Entry::Separator];
            if v.asking_stop {
                out.extend([
                    item(t("Вы действительно хотите остановить установку?", "Do you really want to stop the installation?"), None),
                    item(t("Да, остановить", "Yes, stop it"), Some(Cmd::Stop)),
                    item(t("Нет, продолжить", "No, go on"), Some(Cmd::KeepGoing)),
                ]);
                return out;
            }
            out.extend(stages(v, false));
            out.push(Entry::Separator);
            out.push(if v.paused { item(t("Продолжить", "Resume"), Some(Cmd::Resume)) } else { item(t("Пауза", "Pause"), Some(Cmd::Pause)) });
            out.push(item(t("Остановить", "Stop"), Some(Cmd::AskStop)));
            out
        }
        (Step::Done, _) => {
            let mut out = stages(v, true);
            out.extend([
                Entry::Separator,
                item(t("Daimo готов: F9 включает микрофон", "Daimo is ready: F9 opens the microphone"), None),
                item(t("Его иконка у часов, в стрелке ^", "Its icon is by the clock, under the arrow ^"), None),
                Entry::Separator,
                item(t("Готово", "Finish"), Some(Cmd::Finish)),
            ]);
            out
        }
        _ => vec![
            Entry::Field { label: t("Программа и модели", "Program and models"), value: v.program.clone(), command: Cmd::ChooseFolder },
            Entry::Field { label: t("Папка заметок", "Folder of notes"), value: v.notes.clone(), command: Cmd::ChooseNotes },
            item(t("Около 3 ГБ. Настройки остаются в профиле.", "About 3 GB. The settings stay in the profile."), None),
            Entry::Item { label: t("Ярлык на рабочем столе", "Shortcut on the desktop"), checked: Some(v.desktop), enabled: true, command: Some(Cmd::ToggleDesktop), action: None },
            Entry::Separator,
            item(t("Установить", "Install"), Some(Cmd::Install)),
            item(t("Отмена", "Cancel"), Some(Cmd::Cancel)),
        ],
    }
}

/// A small note when the menu was closed by a click elsewhere while the files come: the installation goes on by the
/// clock. It stays until its «Окей».
pub fn still_here(russian: bool) -> Vec<Entry<Cmd, Bar>> {
    let t = |r: &str, e: &str| if russian { r.to_string() } else { e.to_string() };
    vec![
        Entry::Note { label: t("Установка идёт здесь, у часов. Не видно: она в стрелке ^", "The installation goes on here, by the clock. Not seen: it is under ^"), icon: Sign::Clock },
        item(t("Окей", "Okay"), Some(Cmd::Dismiss)),
    ]
}

/// A small note that pops up by itself when everything is in: «Окей» starts Daimo and ends the installer.
pub fn installed(russian: bool) -> Vec<Entry<Cmd, Bar>> {
    let t = |r: &str, e: &str| if russian { r.to_string() } else { e.to_string() };
    vec![
        Entry::Note { label: t("Daimo установлен", "Daimo is installed"), icon: Sign::Clock },
        item(t("Окей", "Okay"), Some(Cmd::Finish)),
    ]
}

/// The ring of the icon and of the header: off before, loading with a blue core while the files come, a green core
/// when they are in.
pub fn state_of(step: Step, failed: bool) -> tray::State {
    let (ring, core) = match (step, failed) {
        (_, true) => (Ring::Off, None),
        (Step::Fetching, _) => (Ring::Loading, Some(Core::Thinking)),
        (Step::Done, _) => (Ring::Listening, Some(Core::Transcribing)),
        _ => (Ring::Off, None),
    };
    tray::State { ring, core, level: 0.0, acting: false, error: failed, compacting: false, vad: false, recog: false }
}


fn palette() -> trayui::theme::Palette {
    let dark = trayui::popup::system_dark();
    let pick = |d: &str, l: &str| trayui::theme::Rgb::parse(if dark { d } else { l }).unwrap();
    // the palettes of the tutor's menu (voice/config.json, themes), which the installer has before the program
    trayui::theme::Palette {
        bg: pick("#1C2126", "#F3F5F6"),
        border: pick("#39434B", "#C9D1D6"),
        text: pick("#E6ECEF", "#1E2A32"),
        text_dim: pick("#7F8C95", "#8A979F"),
        hover: pick("#2B343B", "#FFF0DC"),
        hover_text: pick("#FFFFFF", "#1E2A32"),
        accent: pick("#FF9A1F", "#FF8A00"),
        separator: pick("#2F383F", "#DCE2E6"),
        place: pick("#5FA8A0", "#3E8A82"),
        memory: pick("#A78BFA", "#7C5CD6"),
    }
}

fn view_of(shared: &Mutex<Shared>, default_program: &PathBuf, default_notes: &PathBuf, russian: bool) -> View {
    let s = shared.lock().unwrap();
    let w = &s.wiz;
    let secs = s.stage_started.map(|t| t.elapsed().as_secs_f64()).unwrap_or(0.0);
    let frac = if w.bytes_total > 0 { (w.bytes_done as f32 / w.bytes_total as f32).min(1.0) } else { w.fraction() };
    View {
        step: w.step,
        program: w.install_into.clone().map(|d| spawn::names::folder_in(&d)).unwrap_or_else(|| default_program.clone()).display().to_string(),
        notes: w.notes.clone().unwrap_or_else(|| default_notes.clone()).display().to_string(),
        stage: w.stage,
        file: s.file.clone(),
        models: (w.fetched, w.total),
        transfer: if w.bytes_total > 0 || w.bytes_done > 0 { transfer_short(w.bytes_done, w.bytes_total, secs, russian) } else { String::new() },
        permille: (frac * 1000.0).round() as u16,
        error: s.error.clone(),
        russian,
        paused: s.control.paused.load(std::sync::atomic::Ordering::Relaxed),
        asking_stop: s.asking_stop,
        desktop: w.desktop,
    }
}

/// Runs the installer by the clock until it ends.
pub fn run(shared: Arc<Mutex<Shared>>, start: Start, default_program: PathBuf, default_notes: PathBuf, trial: bool) {
    let russian = crate::russian_person();
    let locale = if russian { "ru" } else { "en" }.to_string();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Cmd>();
    let mut anim = Animator::default();
    let failed = |s: &Mutex<Shared>| s.lock().unwrap().error.is_some();
    let step = |s: &Mutex<Shared>| s.lock().unwrap().wiz.step;
    let (key, _) = anim.step(state_of(step(&shared), failed(&shared)), 0.0);
    let icon = TrayIconBuilder::new()
        .with_icon(Icon::from_rgba(tray::draw(&key), tray::SIZE, tray::SIZE).unwrap())
        .with_tooltip(if russian { "Установка Daimo" } else { "Daimo setup" })
        .build()
        .ok();
    let open_menu = {
        let (shared, tx, dp, dn, locale) = (shared.clone(), tx.clone(), default_program.clone(), default_notes.clone(), locale.clone());
        move || {
            let v = view_of(&shared, &dp, &dn, russian);
            let sub = if russian { "Установка" } else { "Setup" }.to_string();
            let (live, fresh, words) = (shared.clone(), shared.clone(), shared.clone());
            let (dp2, dn2) = (dp.clone(), dn.clone());
            let sub2 = sub.clone();
            trayui::popup::show_titled(
                entries(&v),
                palette(),
                tx.clone(),
                Box::new(move || {
                    // one lock: the guard of a first lock lives to the end of its expression
                    let s = live.lock().unwrap();
                    state_of(s.wiz.step, s.error.is_some())
                }),
                sub,
                locale.clone(),
                Box::new(move || (entries(&view_of(&fresh, &dp2, &dn2, russian)), sub2.clone())),
                std::time::Duration::from_millis(250),
                0.9,
                Some(Box::new(move || {
                    let s = words.lock().unwrap();
                    let ru = russian;
                    match (s.wiz.step, s.error.is_some()) {
                        (_, true) => if ru { "Ошибка установки" } else { "The installation failed" },
                        (Step::Fetching, _) => if ru { "Устанавливается" } else { "Installing" },
                        (Step::Done, _) => if ru { "Готов" } else { "Ready" },
                        _ => "Daimo",
                    }
                    .to_string()
                })),
            );
        }
    };
    // a small note by the clock, kept until its «Окей»: the header of the menu over its rows
    let note = {
        let (tx, locale) = (tx.clone(), locale.clone());
        move |e: Vec<Entry<Cmd, Bar>>, step: Step| {
            let again = e.clone();
            trayui::popup::show_titled(
                e,
                palette(),
                tx.clone(),
                Box::new(move || state_of(step, false)),
                String::new(),
                locale.clone(),
                Box::new(move || (again.clone(), String::new())),
                std::time::Duration::from_secs(3600),
                0.9,
                Some(Box::new(|| "Daimo".to_string())),
            );
            trayui::popup::keep_open(true);
        }
    };
    // the installer opens at once, and before «Установить» a click elsewhere does not close it
    open_menu();
    trayui::popup::keep_open(true);
    unsafe {
        SetTimer(std::ptr::null_mut(), 0, (1000.0 / tray::MAX_FPS) as u32, None);
    }
    let (mut shown, mut last) = (key, std::time::Instant::now());
    // the menu was open a moment ago; the note of a menu closed during the installation is said once; the note of
    // the end pops up once
    let (mut was_open, mut told, mut ended) = (true, false, false);
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
        if msg.message == WM_TIMER && msg.hwnd.is_null() {
            while let Ok(e) = TrayIconEvent::receiver().try_recv() {
                if let TrayIconEvent::Click { button_state: MouseButtonState::Up, button: MouseButton::Left | MouseButton::Right, .. } = e {
                    open_menu();
                }
            }
            while let Ok(c) = rx.try_recv() {
                match c {
                    Cmd::ChooseFolder => {
                        if let Some(d) = crate::ui::ask_folder(if russian {
                            "Daimo: куда установить (около 3 ГБ вместе с моделями)"
                        } else {
                            "Daimo: where to install it (about 3 GB with the models)"
                        }) {
                            shared.lock().unwrap().wiz.install_into = Some(d);
                        }
                        open_menu();
                    }
                    Cmd::ChooseNotes => {
                        if let Some(d) = crate::ui::ask_folder(if russian { "Daimo: папка ваших заметок" } else { "Daimo: the folder of your notes" }) {
                            shared.lock().unwrap().wiz.notes = Some(d);
                        }
                        open_menu();
                    }
                    Cmd::Install => {
                        // the files come: the menu may be closed now, a note then says where it goes on
                        trayui::popup::keep_open(false);
                        let (into, notes) = {
                            let mut s = shared.lock().unwrap();
                            s.wiz.step = Step::Fetching;
                            (s.wiz.install_into.clone(), s.wiz.notes.clone())
                        };
                        start(into, notes);
                    }
                    Cmd::Cancel => unsafe { PostQuitMessage(0) },
                    Cmd::Finish => {
                        // Daimo starts now, at the «Окей» of the end, not behind the person's back
                        let exe = shared.lock().unwrap().exe.clone();
                        if let (false, Some(exe)) = (trial, exe) {
                            let _ = spawn::command(&exe).current_dir(exe.parent().unwrap_or(&exe)).spawn();
                        }
                        unsafe { PostQuitMessage(0) }
                    }
                    Cmd::Nothing | Cmd::Dismiss => {}
                    Cmd::Pause | Cmd::Resume => {
                        shared.lock().unwrap().control.paused.store(c == Cmd::Pause, std::sync::atomic::Ordering::Relaxed);
                    }
                    Cmd::AskStop | Cmd::KeepGoing => shared.lock().unwrap().asking_stop = c == Cmd::AskStop,
                    Cmd::Stop => {
                        let s = shared.lock().unwrap();
                        s.control.paused.store(false, std::sync::atomic::Ordering::Relaxed);
                        s.control.stopped.store(true, std::sync::atomic::Ordering::Relaxed);
                        unsafe { PostQuitMessage(0) };
                    }
                    Cmd::ToggleDesktop => {
                        let mut s = shared.lock().unwrap();
                        s.wiz.desktop = !s.wiz.desktop;
                    }
                    Cmd::Open => open_menu(),
                }
            }
            let open = trayui::popup::is_open();
            if step(&shared) == Step::Fetching && was_open && !open && !told {
                told = true;
                note(still_here(russian), Step::Fetching);
            }
            if step(&shared) == Step::Done && !failed(&shared) && !ended {
                ended = true;
                note(installed(russian), Step::Done);
            }
            was_open = trayui::popup::is_open();
            let now = std::time::Instant::now();
            let (k, _) = anim.step(state_of(step(&shared), failed(&shared)), now.duration_since(last).as_secs_f32());
            last = now;
            if k != shown {
                if let (Some(icon), Ok(i)) = (&icon, Icon::from_rgba(tray::draw(&k), tray::SIZE, tray::SIZE)) {
                    let _ = icon.set_icon(Some(i));
                }
                shown = k;
            }
        }
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(step: Step) -> View {
        View {
            step,
            program: "D:/Apps/Daimo".into(),
            notes: "D:/Notes".into(),
            stage: Stage::Models,
            file: "whisper/ggml-base.bin".into(),
            models: (3, 40),
            transfer: "1.5 из 3.2 ГБ · 25.6 МБ/с · ещё 1 мин".into(),
            permille: 470,
            error: None,
            russian: true,
            paused: false,
            asking_stop: false,
            desktop: true,
        }
    }

    fn labels(e: &[Entry<Cmd, Bar>]) -> Vec<String> {
        e.iter()
            .map(|x| match x {
                Entry::Item { label, .. }
                | Entry::Sub { label, .. }
                | Entry::Slider { label, .. }
                | Entry::Progress { label, .. }
                | Entry::Stage { label, .. }
                | Entry::Note { label, .. } | Entry::Text { label, .. } | Entry::Doing { label, .. } | Entry::Fold { label, .. } | Entry::Choice { label, .. } => label.clone(),
                Entry::Field { label, value, .. } => format!("{label}: {value}"),
                Entry::HintFooter { secondary, primary } => format!("{} | {}", secondary.0, primary.0),
                Entry::HintTabs { tabs, .. } => tabs.iter().map(|t| t.0.as_str()).collect::<Vec<_>>().join(" | "),
                Entry::Separator => "—".into(),
                Entry::Setting { row, .. } => labels(std::slice::from_ref(row.as_ref())).remove(0),
                // rows of the main window's chat and command cards: the installer's menu never has them
                Entry::Message { .. } | Entry::Command(_) => String::new(),
            })
            .collect()
    }

    #[test]
    fn before_the_installation_the_menu_is_the_two_folders_with_a_pencil_and_install() {
        let e = entries(&view(Step::Welcome));
        assert_eq!(
            labels(&e),
            ["Программа и модели: D:/Apps/Daimo", "Папка заметок: D:/Notes", "Около 3 ГБ. Настройки остаются в профиле.", "Ярлык на рабочем столе", "—", "Установить", "Отмена"]
        );
        assert!(matches!(&e[0], Entry::Field { command: Cmd::ChooseFolder, .. }));
        assert!(matches!(&e[1], Entry::Field { command: Cmd::ChooseNotes, .. }));
        assert!(matches!(&e[5], Entry::Item { command: Some(Cmd::Install), .. }));
        assert!(!Cmd::Install.closes_menu(), "the menu stays to show the progress");
    }

    /// The person asked for a shortcut on the desktop (2026-12-06): a checkbox before «Установить», ticked, which a
    /// click unticks without closing the menu.
    #[test]
    fn before_the_installation_a_ticked_checkbox_offers_a_shortcut_on_the_desktop() {
        let row = |v: &View| entries(v).into_iter().find(|e| matches!(e, Entry::Item { command: Some(Cmd::ToggleDesktop), .. }));
        let ticked = row(&view(Step::Welcome)).expect("a row for the desktop shortcut");
        assert!(matches!(&ticked, Entry::Item { label, checked: Some(true), enabled: true, .. } if label == "Ярлык на рабочем столе"), "{ticked:?}");
        let unticked = row(&View { desktop: false, ..view(Step::Welcome) }).unwrap();
        assert!(matches!(unticked, Entry::Item { checked: Some(false), .. }));
        assert!(!Cmd::ToggleDesktop.closes_menu(), "the menu stays to show the tick");
        let install = entries(&view(Step::Welcome)).iter().position(|e| matches!(e, Entry::Item { command: Some(Cmd::Install), .. })).unwrap();
        let toggle = entries(&view(Step::Welcome)).iter().position(|e| matches!(e, Entry::Item { command: Some(Cmd::ToggleDesktop), .. })).unwrap();
        assert!(toggle < install, "chosen before «Установить»");
    }

    #[test]
    fn while_the_files_come_the_menu_shows_the_bar_and_the_stages_as_a_path() {
        let e = entries(&view(Step::Fetching));
        assert!(
            matches!(&e[0], Entry::Progress { label, figure, permille: 470, note, .. } if label == "Скачиваю модели" && figure == "47%" && note.contains("МБ/с")),
            "the stage, the percent, the speed: {:?}",
            e[0]
        );
        let phases: Vec<_> = e.iter().filter_map(|x| if let Entry::Stage { phase, .. } = x { Some(*phase) } else { None }).collect();
        assert_eq!(phases, [Phase::Done, Phase::Done, Phase::Now, Phase::Later]);
        assert!(matches!(&e[4], Entry::Stage { note, .. } if note == "3 / 40"), "the models counted beside their stage");
    }

    /// The menu closed by a click elsewhere while the files come: a small note says where the installation goes on.
    #[test]
    fn a_menu_closed_during_the_installation_leaves_a_note_where_it_lives() {
        let e = still_here(true);
        assert!(matches!(&e[0], Entry::Note { label, .. } if label.contains("здесь") && label.contains("^")));
        assert!(matches!(e.last(), Some(Entry::Item { command: Some(Cmd::Dismiss), .. })));
        assert!(Cmd::Dismiss.closes_menu());
    }

    /// Installed: a small note pops up by itself, and its «Окей» starts Daimo and ends the installer.
    #[test]
    fn when_installed_a_note_pops_up_and_its_okay_starts_daimo() {
        let e = installed(true);
        assert_eq!(e.len(), 2);
        assert!(matches!(&e[0], Entry::Note { label, .. } if label.contains("установлен")));
        assert!(matches!(e.last(), Some(Entry::Item { label, command: Some(Cmd::Finish), .. }) if label == "Окей"));
    }

    #[test]
    fn the_download_can_be_paused_and_stopped_after_a_question() {
        let e = entries(&view(Step::Fetching));
        assert!(e.iter().any(|x| matches!(x, Entry::Item { command: Some(Cmd::Pause), .. })));
        assert!(e.iter().any(|x| matches!(x, Entry::Item { command: Some(Cmd::AskStop), .. })), "stop asks first");
        let paused = entries(&View { paused: true, ..view(Step::Fetching) });
        assert!(paused.iter().any(|x| matches!(x, Entry::Item { label, command: Some(Cmd::Resume), .. } if label == "Продолжить")));
        assert!(matches!(&paused[0], Entry::Progress { label, moving: false, .. } if label == "Пауза"), "paused: the glint of the bar stands still");
        assert!(matches!(&e[0], Entry::Progress { moving: true, .. }), "while the files come the glint runs");
        let asking = entries(&View { asking_stop: true, ..view(Step::Fetching) });
        assert!(labels(&asking).iter().any(|l| l == "Вы действительно хотите остановить установку?"));
        assert!(asking.iter().any(|x| matches!(x, Entry::Item { command: Some(Cmd::Stop), .. })));
        assert!(asking.iter().any(|x| matches!(x, Entry::Item { command: Some(Cmd::KeepGoing), .. })));
        for c in [Cmd::Pause, Cmd::Resume, Cmd::AskStop, Cmd::KeepGoing] {
            assert!(!c.closes_menu(), "{c:?}: the menu stays to show what changed");
        }
        assert!(Cmd::Stop.closes_menu(), "stopped: the installer ends");
    }

    #[test]
    fn when_done_the_menu_ends_with_finish_and_the_core_is_green() {
        let e = entries(&view(Step::Done));
        assert!(matches!(e.last(), Some(Entry::Item { command: Some(Cmd::Finish), .. })));
        assert!(e.iter().all(|x| !matches!(x, Entry::Stage { phase: Phase::Now | Phase::Later, .. })), "every stage done");
        assert!(labels(&e).iter().any(|l| l.contains("у часов")), "it says where the icon is");
        assert_eq!(state_of(Step::Done, false).core, Some(Core::Transcribing), "the green core of the tutor");
        assert_eq!(state_of(Step::Fetching, false).ring, Ring::Loading, "the ring turns while the files come");
    }
}

/// The line under the bar: «24 из 166 МБ · 8.0 МБ/с · ещё 18 с», in gigabytes when the whole is over one.
pub fn transfer_short(done: u64, total: u64, secs: f64, russian: bool) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    let (of, mb, gb, speed_unit, s, min) = if russian { ("из", "МБ", "ГБ", "МБ/с", "с", "мин") } else { ("of", "MB", "GB", "MB/s", "s", "min") };
    if total == 0 {
        return format!("{} {mb}", (done as f64 / MB).round() as u64);
    }
    let sizes = if total as f64 >= 1024.0 * MB {
        format!("{:.1} {of} {:.1} {gb}", done as f64 / MB / 1024.0, total as f64 / MB / 1024.0)
    } else {
        format!("{} {of} {} {mb}", (done as f64 / MB).round() as u64, (total as f64 / MB).round() as u64)
    };
    if done == 0 || secs <= 0.0 {
        return sizes;
    }
    let speed = done as f64 / MB / secs;
    let rest = total.saturating_sub(done) as f64 / MB / speed;
    let rest = if rest < 60.0 { format!("{} {s}", rest.round() as u64) } else { format!("{} {min}", (rest / 60.0).round() as u64) };
    let rest = if russian { format!("ещё {rest}") } else { format!("{rest} left") };
    format!("{sizes} · {speed:.1} {speed_unit} · {rest}")
}

#[cfg(test)]
mod short_tests {
    #[test]
    fn the_line_over_the_bar_is_short_and_in_the_language_of_the_person() {
        let mb = 1024 * 1024;
        assert_eq!(super::transfer_short(24 * mb, 166 * mb, 5.0, true), "24 из 166 МБ · 4.8 МБ/с · ещё 30 с");
        assert_eq!(super::transfer_short(24 * mb, 166 * mb, 5.0, false), "24 of 166 MB · 4.8 MB/s · 30 s left");
        assert_eq!(super::transfer_short(1536 * mb, 3226 * mb, 60.0, true), "1.5 из 3.2 ГБ · 25.6 МБ/с · ещё 1 мин");
    }
}
