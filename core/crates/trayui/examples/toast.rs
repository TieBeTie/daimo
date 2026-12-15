//! The small notification by the clock, without starting Daimo.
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
    // the small notification: the header says where Daimo lives, one line says what to do when it is not seen
    let rows: Vec<Entry<Cmd, NoSlide>> = vec![
        Entry::Note { label: "Иконка у часов. Не видно: она в стрелке ^".into(), icon: Icon::Clock },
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
        "Здесь живёт Daimo".into(),
        "ru".into(),
        Box::new(move || (again.clone(), "Здесь живёт Daimo".into())),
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
