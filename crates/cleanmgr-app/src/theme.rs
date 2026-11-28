use std::collections::HashMap;
use std::path::Path;

use cleanmgr_core::ini::IniFile;
use eframe::egui::Color32;

#[derive(Debug, Clone)]
pub struct UiTheme {
    pub name: String,
    pub is_dark: bool,
    pub back_color: Color32,
    pub fore_color: Color32,
    pub sidebar_color: Color32,
    pub sidebar_fore_color: Color32,
    pub header_color: Color32,
    pub header_fore_color: Color32,
    pub accent_color: Color32,
    pub card_back_color: Color32,
    pub card_fore_color: Color32,
    pub link_color: Color32,
    pub gain_color: Color32,
    pub muted_fore_color: Color32,
    pub border_color: Color32,
    #[allow(dead_code)]
    pub font_name: String,
}

impl Default for UiTheme {
    fn default() -> Self {
        Self {
            name: "Light (default)".to_string(),
            is_dark: false,
            back_color: Color32::WHITE,
            fore_color: Color32::from_rgb(32, 32, 32),
            sidebar_color: Color32::from_rgb(243, 243, 243),
            sidebar_fore_color: Color32::from_rgb(32, 32, 32),
            header_color: Color32::from_rgb(243, 242, 241),
            header_fore_color: Color32::from_rgb(32, 32, 32),
            accent_color: Color32::from_rgb(0, 120, 212),
            card_back_color: Color32::from_rgb(218, 216, 213),
            card_fore_color: Color32::BLACK,
            link_color: Color32::from_rgb(0, 117, 206),
            gain_color: Color32::from_rgb(0, 90, 158),
            muted_fore_color: Color32::from_rgb(102, 102, 102),
            border_color: Color32::from_rgb(220, 220, 220),
            font_name: "Segoe UI".to_string(),
        }
    }
}

pub fn load_themes(ui_ini_path: &Path) -> (Vec<String>, HashMap<String, UiTheme>) {
    let mut order = Vec::new();
    let mut map = HashMap::new();

    let light = UiTheme::default();
    order.push(light.name.clone());
    map.insert(light.name.clone(), light);

    let ini = IniFile::load(ui_ini_path);
    for name in ini.get_sections() {
        let lower = name.to_ascii_lowercase();
        let is_dark_guess = lower.contains("dark")
            || lower.contains("terminal")
            || lower.contains("electron")
            || lower.contains("vue")
            || lower.contains("azure")
            || lower.contains("monokai")
            || lower.contains("pretty")
            || lower.contains("purple");

        let back = parse_hex(
            ini.get_opt(&name, "BackColor").as_deref(),
            if is_dark_guess {
                Color32::from_rgb(30, 30, 30)
            } else {
                Color32::WHITE
            },
        );
        let fore = parse_hex(
            ini.get_opt(&name, "FontColor").as_deref(),
            if is_dark_guess {
                Color32::from_rgb(215, 215, 215)
            } else {
                Color32::from_rgb(32, 32, 32)
            },
        );
        let c_tab = parse_hex(
            ini.get_opt(&name, "cTab").as_deref(),
            if is_dark_guess {
                Color32::from_rgb(37, 37, 38)
            } else {
                Color32::from_rgb(243, 243, 243)
            },
        );
        let c_tab_font = parse_hex(
            ini.get_opt(&name, "cTabFont").as_deref(),
            if is_dark_guess {
                fore
            } else {
                Color32::from_rgb(32, 32, 32)
            },
        );
        let c_desc = parse_hex(ini.get_opt(&name, "cDesc").as_deref(), c_tab);
        let c_desc_font = parse_hex(ini.get_opt(&name, "cDescFont").as_deref(), fore);
        let l_gain = parse_hex(
            ini.get_opt(&name, "lGain").as_deref(),
            if is_dark_guess {
                Color32::WHITE
            } else {
                Color32::from_rgb(0, 90, 158)
            },
        );
        let links = parse_hex(
            ini.get_opt(&name, "links").as_deref(),
            Color32::from_rgb(0, 117, 206),
        );
        let accent = parse_hex(ini.get_opt(&name, "uTabW").as_deref(), links);
        let font_name = ini.get(&name, "Font", "Segoe UI");

        let is_dark = is_dark_guess || luminance(back) < 128.0;

        let theme = UiTheme {
            name: name.clone(),
            is_dark,
            back_color: back,
            fore_color: fore,
            sidebar_color: c_tab,
            sidebar_fore_color: c_tab_font,
            header_color: c_tab,
            header_fore_color: c_tab_font,
            accent_color: accent,
            card_back_color: c_desc,
            card_fore_color: c_desc_font,
            link_color: links,
            gain_color: l_gain,
            muted_fore_color: if is_dark {
                Color32::from_rgb(160, 160, 160)
            } else {
                Color32::from_rgb(100, 100, 100)
            },
            border_color: if is_dark {
                Color32::from_rgb(62, 62, 66)
            } else {
                Color32::from_rgb(220, 220, 220)
            },
            font_name: if font_name.trim().is_empty() {
                "Segoe UI".to_string()
            } else {
                font_name
            },
        };

        if !map.contains_key(&name) {
            order.push(name.clone());
        }
        map.insert(name, theme);
    }

    (order, map)
}

fn luminance(c: Color32) -> f32 {
    0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32
}

fn parse_hex(hex: Option<&str>, fallback: Color32) -> Color32 {
    let raw = match hex {
        Some(h) if !h.trim().is_empty() => h.trim().trim_start_matches('#'),
        _ => return fallback,
    };
    if raw.len() != 6 {
        return fallback;
    }
    if let Ok(rgb) = u32::from_str_radix(raw, 16) {
        let r = ((rgb >> 16) & 0xFF) as u8;
        let g = ((rgb >> 8) & 0xFF) as u8;
        let b = (rgb & 0xFF) as u8;
        Color32::from_rgb(r, g, b)
    } else {
        fallback
    }
}
