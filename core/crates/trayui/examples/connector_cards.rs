//! The card of connectors at work, drawn by the popup itself, without starting Daimo: one call, and a series whose
//! steps unfold by a click. `cargo run -p trayui --example connector_cards -- one|mail|series`; Escape closes it.

use trayui::model::{Act, Entry, Icon, Slide};
use trayui::popup::HintPlacement;
use trayui::theme::{Palette, Rgb};
use windows_sys::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, TranslateMessage, MSG};

#[derive(Debug, Clone, PartialEq)]
struct Cmd;
impl Act for Cmd {
    fn closes_menu(&self) -> bool {
        true
    }
    fn icon(&self) -> Icon {
        Icon::Plus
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
        Cmd
    }
}

type E = Entry<Cmd, NoSlide>;

fn doing(label: &str, icon: Icon, detail: &str) -> E {
    Entry::Doing { label: label.into(), icon: Some(icon), detail: detail.into(), steps: Vec::new() }
}


fn main() {
    let which = std::env::args().nth(1).unwrap_or_else(|| "b".into());
    let rows: Vec<E> = match which.as_str() {
        "one" => vec![doing("Создаю файл", Icon::Drive, "")],
        "mail" => vec![doing("Ищу письма", Icon::Gmail, "")],
        _ => vec![Entry::Doing { label: "Заполняю таблицу".into(), icon: Some(Icon::Sheets), detail: String::new(), steps: vec![
            ("Нашёл письма · отчёт finans-2024".into(), true),
            ("Создал файл · Профдеятельность".into(), true),
            ("Заполнил таблицу · A1:I1".into(), true),
            ("Заполняю таблицу · A2:I9".into(), false),
        ] }],
    };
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
    trayui::popup::show_hint(rows, palette, tx, HintPlacement::Center, None, 0.9);
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
