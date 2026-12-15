//! The signs of the menu and the settings window: Lucide icons (ISC license, icons/LICENSE, release 1.72.0), embedded
//! in the program at build time and drawn with resvg in the ink of the menu, at the pixel size of the menu's scale.
//! A drawn sign is kept per icon, size and ink, so a frame of the menu draws none anew.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::model::Icon;
use crate::theme::Rgb;

/// The SVG of an icon, as Lucide ships it.
pub fn svg(icon: Icon) -> &'static str {
    match icon {
        Icon::Plus => include_str!("../icons/plus.svg"),
        Icon::SignIn => include_str!("../icons/log-in.svg"),
        Icon::SignOut => include_str!("../icons/log-out.svg"),
        Icon::Pencil => include_str!("../icons/pencil.svg"),
        Icon::Clock => include_str!("../icons/clock.svg"),
        Icon::Mic => include_str!("../icons/mic.svg"),
        Icon::Path => include_str!("../icons/route.svg"),
        Icon::Download => include_str!("../icons/download.svg"),
        Icon::Wait => include_str!("../icons/ellipsis.svg"),
        Icon::Person => include_str!("../icons/user.svg"),
        Icon::Brain => include_str!("../icons/brain.svg"),
        Icon::Ear => include_str!("../icons/ear.svg"),
        Icon::Mouth => include_str!("../icons/audio-lines.svg"),
        Icon::Gear => include_str!("../icons/settings.svg"),
        Icon::Log => include_str!("../icons/file-text.svg"),
        Icon::Memory => include_str!("../icons/bookmark.svg"),
        Icon::Book => include_str!("../icons/book-open.svg"),
        Icon::Gmail => include_str!("../icons/gmail.svg"),
        Icon::Calendar => include_str!("../icons/calendar.svg"),
        Icon::Drive => include_str!("../icons/drive.svg"),
        Icon::Docs => include_str!("../icons/docs.svg"),
        Icon::Sheets => include_str!("../icons/sheets.svg"),
        Icon::Premiere => include_str!("../icons/premiere.svg"),
        Icon::Trash => include_str!("../icons/trash.svg"),
        Icon::Interface => include_str!("../icons/monitor.svg"),
        Icon::Feedback => include_str!("../icons/message-square.svg"),
        Icon::Chat => include_str!("../icons/message-circle.svg"),
        Icon::Power => include_str!("../icons/power.svg"),
        Icon::Chip => include_str!("../icons/cpu.svg"),
        Icon::External => include_str!("../icons/external-link.svg"),
        Icon::Search => include_str!("../icons/search.svg"),
        Icon::Terminal => include_str!("../icons/terminal.svg"),
        Icon::Wrench => include_str!("../icons/wrench.svg"),
        Icon::Branch => include_str!("../icons/git-branch.svg"),
        Icon::Send => include_str!("../icons/corner-down-left.svg"),
        Icon::Paperclip => include_str!("../icons/paperclip.svg"),
        Icon::Check => include_str!("../icons/check.svg"),
        Icon::Headphones => include_str!("../icons/headphones.svg"),
        Icon::HeadphonesOff => include_str!("../icons/headphone-off.svg"),
        Icon::MicOff => include_str!("../icons/mic-off.svg"),
        Icon::Chevron => include_str!("../icons/chevron-down.svg"),
        Icon::Sidebar => include_str!("../icons/panel-left.svg"),
        Icon::Folder => include_str!("../icons/folder-open.svg"),
        Icon::Eye => include_str!("../icons/eye.svg"),
    }
}

/// The icon `px` pixels square in `ink`: premultiplied RGBA, row by row.
pub fn render(icon: Icon, px: u32, ink: Rgb) -> Vec<u8> {
    let px = px.max(1);
    let text = svg(icon).replace("currentColor", &format!("#{:02x}{:02x}{:02x}", ink.0, ink.1, ink.2));
    let Ok(tree) = resvg::usvg::Tree::from_str(&text, &resvg::usvg::Options::default()) else { return vec![0; (px * px * 4) as usize] };
    let Some(mut pixmap) = resvg::tiny_skia::Pixmap::new(px, px) else { return Vec::new() };
    let size = tree.size();
    let k = px as f32 / size.width().max(size.height());
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(k, k), &mut pixmap.as_mut());
    pixmap.take()
}

thread_local! {
    static DRAWN: RefCell<HashMap<(Icon, u32, Rgb), std::rc::Rc<Vec<u8>>>> = RefCell::new(HashMap::new());
}

/// [`render`] kept for the next frame.
pub fn cached(icon: Icon, px: u32, ink: Rgb) -> std::rc::Rc<Vec<u8>> {
    DRAWN.with(|d| d.borrow_mut().entry((icon, px, ink)).or_insert_with(|| std::rc::Rc::new(render(icon, px, ink))).clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Icon; 35] = [
        Icon::Plus, Icon::SignIn, Icon::SignOut, Icon::Pencil, Icon::Clock, Icon::Mic, Icon::Path, Icon::Download,
        Icon::Wait, Icon::Person, Icon::Brain, Icon::Ear, Icon::Mouth, Icon::Gear, Icon::Log, Icon::Trash,
        Icon::Interface, Icon::Feedback, Icon::Chat, Icon::Power, Icon::Chip, Icon::External, Icon::Search,
        Icon::Terminal, Icon::Wrench, Icon::Branch, Icon::Send, Icon::Headphones, Icon::HeadphonesOff, Icon::MicOff,
        Icon::Chevron, Icon::Memory, Icon::Sidebar, Icon::Folder, Icon::Eye,
    ];

    #[test]
    fn every_icon_is_a_lucide_svg_drawn_in_the_ink_of_the_menu() {
        let ink = Rgb(0xff, 0x8f, 0x1f);
        for icon in ALL {
            let px = render(icon, 20, ink);
            assert_eq!(px.len(), 20 * 20 * 4, "{icon:?}");
            // premultiplied: a pixel nearly covered holds nearly the ink
            let solid: Vec<&[u8]> = px.chunks_exact(4).filter(|p| p[3] >= 200).collect();
            assert!(!solid.is_empty(), "{icon:?} draws something nearly opaque");
            let near = |c: u8, a: u8, ink: u8| (f32::from(c) * 255.0 / f32::from(a) - f32::from(ink)).abs() <= 3.0;
            assert!(solid.iter().all(|p| near(p[0], p[3], ink.0) && near(p[1], p[3], ink.1) && near(p[2], p[3], ink.2)), "{icon:?} takes the ink");
            assert!(px.chunks_exact(4).any(|p| p[3] == 0), "{icon:?} leaves its ground transparent");
        }
    }

    #[test]
    fn a_larger_scale_draws_more_pixels_not_a_stretched_image() {
        let ink = Rgb(255, 255, 255);
        let opaque = |px: &[u8]| px.chunks_exact(4).filter(|p| p[3] > 128).count();
        let (small, large) = (render(Icon::Gear, 16, ink), render(Icon::Gear, 32, ink));
        assert_eq!(large.len(), 4 * small.len());
        let ratio = opaque(&large) as f32 / opaque(&small).max(1) as f32;
        assert!((2.5..=5.5).contains(&ratio), "the lines stay thin: {ratio}");
    }

    #[test]
    fn the_mouth_is_audio_lines_and_the_license_comes_with_the_icons() {
        assert!(svg(Icon::Mouth).contains("M10 3v18"), "the mouth is Lucide's audio-lines");
        assert!(svg(Icon::Branch).contains("M15 6a9 9 0 0 0-9 9V3"), "a branch is Lucide's git-branch");
        assert!(include_str!("../icons/LICENSE").contains("git-branch.svg"), "the file is listed with its license");
        assert!(include_str!("../icons/LICENSE").starts_with("ISC License"));
        assert!(svg(Icon::External).contains("M10 14 21 3"), "the link out is Lucide's external-link");
        assert!(svg(Icon::Folder).contains("m6 14 1.5-2.9"), "a folder to open is Lucide's folder-open");
        assert!(include_str!("../icons/LICENSE").contains("external-link,"), "external-link, search and terminal are of the Feather part of the license");
        assert!(svg(Icon::Send).contains("M20 4v7a4 4 0 0 1-4 4H4"), "the send arrow is Lucide's corner-down-left");
        assert!(svg(Icon::Headphones).contains("M3 14h3a2 2 0 0 1 2 2v3"), "the voice output is Lucide's headphones");
        assert!(svg(Icon::MicOff).contains("m2 2 20 20") && svg(Icon::HeadphonesOff).contains("m2 2 20 20"), "off is the slashed one");
        assert!(svg(Icon::Chevron).contains("m6 9 6 6 6-6"), "the chevron is Lucide's chevron-down");
        for file in ["corner-down-left.svg", "headphones.svg", "headphone-off.svg", "mic-off.svg", "chevron-down.svg"] {
            assert!(include_str!("../icons/LICENSE").contains(file), "{file} is listed with its license");
        }
        assert!(std::rc::Rc::ptr_eq(&cached(Icon::Ear, 18, Rgb(1, 2, 3)), &cached(Icon::Ear, 18, Rgb(1, 2, 3))), "drawn once");
    }
}
