//! A look at the new kinds of rows without starting Daimo: the greeting with its icons, a field, a bar, the stages.
//! `cargo run -p trayui --example preview`; the window stays until Escape or a click elsewhere.

use trayui::model::{Act, Entry, Icon, Phase, Slide};
use trayui::theme::{Palette, Rgb};
use windows_sys::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, TranslateMessage, MSG};

#[derive(Debug, Clone, PartialEq)]
struct Cmd(Icon);
impl Act for Cmd {
    fn closes_menu(&self) -> bool {
        true
    }
    fn icon(&self) -> Icon {
        self.0
    }
    fn leads(&self) -> bool {
        matches!(self.0, Icon::Download | Icon::Wait)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct NoSlide;
impl Slide for NoSlide {
    type Act = Cmd;
    fn text(&self, _: i32) -> String {
        String::new()
    }
    fn command(&self, _: i32) -> Cmd {
        Cmd(Icon::Plus)
    }
}

fn main() {
    let rows: Vec<Entry<Cmd, NoSlide>> = vec![
        Entry::Sub { label: "Режим: Сократ".into(), items: vec![], icon: Some(Icon::Person) },
        Entry::Sub { label: "Мозг: Claude".into(), items: vec![], icon: Some(Icon::Brain) },
        Entry::Sub { label: "Слух: Whisper".into(), items: vec![], icon: Some(Icon::Ear) },
        Entry::Sub { label: "Голос: Бая".into(), items: vec![], icon: Some(Icon::Mouth) },
        Entry::Sub { label: "Параметры".into(), items: vec![], icon: Some(Icon::Gear) },
        Entry::Separator,
        Entry::Note { label: "Я здесь, иконка у часов. Не видно: она в стрелке ^".into(), icon: Icon::Clock },
        Entry::Note { label: "F9 или щелчок по иконке включает микрофон".into(), icon: Icon::Mic },
        Entry::Note { label: "Начнём со знакомства, я всё покажу".into(), icon: Icon::Path },
        Entry::Separator,
        Entry::Field { label: "Папка заметок".into(), value: "D:/Notes".into(), command: Cmd(Icon::Pencil) },
        Entry::Progress { label: "Скачиваю модели".into(), figure: "47%".into(), permille: 470, note: "1.5 из 3.2 ГБ · 25.6 МБ/с · ещё 1 мин".into(), moving: true },
        Entry::Stage { label: "Скачать программу".into(), phase: Phase::Done, note: String::new() },
        Entry::Stage { label: "Скачать модели".into(), phase: Phase::Now, note: "3 / 40".into() },
        Entry::Stage { label: "Сделать ярлык".into(), phase: Phase::Later, note: String::new() },
        Entry::Separator,
        Entry::Item { label: "Claude".into(), checked: Some(true), enabled: false, command: None, action: Some(("Выйти".into(), Cmd(Icon::SignOut))) },
        Entry::Item { label: "Codex".into(), checked: Some(false), enabled: true, command: Some(Cmd(Icon::Download)), action: Some(("(не установлен)".into(), Cmd(Icon::Download))) },
        Entry::Item { label: "Codex".into(), checked: Some(false), enabled: false, command: None, action: Some(("(устанавливается…)".into(), Cmd(Icon::Wait))) },
        Entry::Item { label: "Своя модель…".into(), checked: None, enabled: true, command: Some(Cmd(Icon::Plus)), action: Some((String::new(), Cmd(Icon::Plus))) },
    ];
    let pick = |s: &str| Rgb::parse(s).unwrap();
    let palette = Palette {
        bg: pick("#1C2126"),
        border: pick("#39434B"),
        text: pick("#E6ECEF"),
        text_dim: pick("#7F8C95"),
        hover: pick("#2B343B"),
        hover_text: pick("#FFFFFF"),
        accent: pick("#FF9A1F"),
        separator: pick("#2F383F"),
        place: pick("#5FA8A0"),
        memory: pick("#A78BFA"),
    };
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let again = rows.clone();
    trayui::popup::show_titled(
        rows,
        palette,
        tx,
        Box::new(|| trayui::tray::State { ring: trayui::tray::Ring::Listening, core: Some(trayui::tray::Core::Transcribing), level: 0.0, acting: false, error: false, compacting: false, vad: false, recog: false }),
        "Первый запуск".into(),
        "ru".into(),
        Box::new(move || (again.clone(), "Первый запуск".into())),
        std::time::Duration::from_secs(3600),
        0.9,
        Some(Box::new(|| "Daimo".into())),
    );
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
