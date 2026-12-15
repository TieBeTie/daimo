//! The colours of the popup menu: two palettes in voice/config.json (`themes.light`, `themes.dark`) and the choice
//! `theme`: "auto" (follows Windows), "light" or "dark".

use std::collections::BTreeMap;

pub type Colors = BTreeMap<String, String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    /// "#rrggbb".
    pub fn parse(s: &str) -> Option<Rgb> {
        let h = s.strip_prefix('#')?;
        if h.len() != 6 || !h.is_ascii() {
            return None;
        }
        let byte = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
        Some(Rgb(byte(0)?, byte(2)?, byte(4)?))
    }

    /// `a` at t = 0 to `b` at t = 1.
    pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
        let m = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t.clamp(0.0, 1.0)).round() as u8;
        Rgb(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
    }

    /// The GDI COLORREF: 0x00BBGGRR.
    pub fn colorref(self) -> u32 {
        u32::from(self.0) | u32::from(self.1) << 8 | u32::from(self.2) << 16
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub bg: Rgb,
    pub border: Rgb,
    pub text: Rgb,
    pub text_dim: Rgb,
    pub hover: Rgb,
    pub hover_text: Rgb,
    pub accent: Rgb,
    pub separator: Rgb,
    /// the third, muted colour: the cards of Daimo's moves and settings (goto, set, hint), beside the accent of its
    /// tools and the grey of the assistant's own
    pub place: Rgb,
    /// the colour of memory: a fact written or forgotten, its card and its sign (interface-demo-task, item 9)
    pub memory: Rgb,
}

impl Palette {
    /// From the keys of a palette in the config; a missing or malformed colour stays the neutral grey.
    pub fn from_colors(c: &Colors) -> Palette {
        let get = |key: &str| c.get(key).and_then(|v| Rgb::parse(v)).unwrap_or(Rgb(0x80, 0x80, 0x80));
        Palette {
            bg: get("bg"),
            border: get("border"),
            text: get("text"),
            text_dim: get("text_dim"),
            hover: get("hover"),
            hover_text: get("hover_text"),
            accent: get("accent"),
            separator: get("separator"),
            place: get("place"),
            memory: get("memory"),
        }
    }
}

/// The palette of the theme setting, from the palettes of the config.
pub fn palette_for(setting: &str, themes: &BTreeMap<String, Colors>, system_dark: bool) -> Palette {
    Palette::from_colors(&themes.get(resolve(setting, system_dark)).cloned().unwrap_or_default())
}

/// The palette name to use: "light" or "dark"; "auto" and anything unknown follow the system.
pub fn resolve(setting: &str, system_dark: bool) -> &'static str {
    match setting {
        "light" => "light",
        "dark" => "dark",
        _ if system_dark => "dark",
        _ => "light",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_is_hash_and_six_hex_digits() {
        assert_eq!(Rgb::parse("#1b2a33"), Some(Rgb(0x1b, 0x2a, 0x33)));
        assert_eq!(Rgb::parse("1b2a33"), None);
        assert_eq!(Rgb::parse("#12345"), None);
        assert_eq!(Rgb::parse("#gggggg"), None);
    }

    #[test]
    fn a_mix_runs_from_one_colour_to_the_other() {
        let (a, b) = (Rgb(0, 100, 255), Rgb(100, 200, 55));
        assert_eq!(Rgb::mix(a, b, 0.0), a);
        assert_eq!(Rgb::mix(a, b, 1.0), b);
        assert_eq!(Rgb::mix(a, b, 0.5), Rgb(50, 150, 155));
        assert_eq!(Rgb::mix(a, b, 7.0), b, "clamped");
    }

    #[test]
    fn gdi_wants_blue_green_red() {
        assert_eq!(Rgb(1, 2, 3).colorref(), 0x0003_0201);
    }

    #[test]
    fn a_palette_takes_what_the_config_gives() {
        let mut c = Colors::new();
        c.insert("bg".into(), "#ffffff".into());
        c.insert("accent".into(), "#ff8f1f".into());
        c.insert("text".into(), "nonsense".into());
        c.insert("place".into(), "#5fa8a0".into());
        c.insert("memory".into(), "#a78bfa".into());
        let p = Palette::from_colors(&c);
        assert_eq!(p.memory, Rgb(0xa7, 0x8b, 0xfa), "the colour of memory");
        assert_eq!(p.place, Rgb(0x5f, 0xa8, 0xa0), "the third colour: moves and settings of Daimo");
        assert_eq!(p.bg, Rgb(255, 255, 255));
        assert_eq!(p.accent, Rgb(0xff, 0x8f, 0x1f));
        assert_eq!(p.text, Palette::from_colors(&Colors::new()).text, "a malformed colour is the neutral one");
    }

    #[test]
    fn auto_follows_windows_and_the_rest_is_fixed() {
        assert_eq!(resolve("auto", true), "dark");
        assert_eq!(resolve("auto", false), "light");
        assert_eq!(resolve("light", true), "light");
        assert_eq!(resolve("dark", false), "dark");
        assert_eq!(resolve("whatever", true), "dark");
    }
}
