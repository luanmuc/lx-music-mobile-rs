//! 由原版 `src/theme/themes/themes.ts`（B24）提取的内置主题调色板。
//! 不手写色值，仅做 rgba/var() 解析与透明色合成，供 Rust 主题状态与 Slint 全局主题色使用。

#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub id: &'static str,
    pub name: &'static str,
    pub is_dark: bool,
    pub bg_image: &'static str,
    pub primary: &'static str,
    pub background: &'static str,
    pub surface: &'static str,
    pub surface_alt: &'static str,
    pub text: &'static str,
    pub muted: &'static str,
    pub border: &'static str,
    pub primary_soft: &'static str,
    pub danger: &'static str,
}

pub const THEMES: &[ThemePalette] = &[
    ThemePalette { id: "green", name: "绿意盎然", is_dark: false, bg_image: "", primary: "#4daf7c", background: "#f1f9f5", surface: "#ffffff", surface_alt: "#f4f4f4", text: "#424242", muted: "#9b9b9b", border: "#dedede", primary_soft: "#e1f1e9", danger: "#ef4444" },
    ThemePalette { id: "blue", name: "蓝田生玉", is_dark: false, bg_image: "", primary: "#3498db", background: "#eff7fc", surface: "#ffffff", surface_alt: "#f4f4f4", text: "#424242", muted: "#9b9b9b", border: "#dedede", primary_soft: "#ddedf9", danger: "#ef4444" },
    ThemePalette { id: "blue_plus", name: "蛋雅深蓝", is_dark: false, bg_image: "", primary: "#4d83af", background: "#edf2f7", surface: "#ffffff", surface_alt: "#f4f4f4", text: "#424242", muted: "#9b9b9b", border: "#dedede", primary_soft: "#e1eaf1", danger: "#ef4444" },
    ThemePalette { id: "orange", name: "橙黄橘绿", is_dark: false, bg_image: "", primary: "#f5ab35", background: "#fef8ef", surface: "#ffffff", surface_alt: "#f4f4f4", text: "#424242", muted: "#9b9b9b", border: "#dedede", primary_soft: "#fdf1dd", danger: "#ef4444" },
    ThemePalette { id: "brown", name: "泥牛入海", is_dark: false, bg_image: "", primary: "#bc8044", background: "#faf5f0", surface: "#ffffff", surface_alt: "#f4f4f4", text: "#424242", muted: "#9b9b9b", border: "#dedede", primary_soft: "#f4e9df", danger: "#ef4444" },
    ThemePalette { id: "red", name: "热情似火", is_dark: false, bg_image: "", primary: "#d64541", background: "#fcf0f0", surface: "#ffffff", surface_alt: "#f4f4f4", text: "#424242", muted: "#9b9b9b", border: "#dedede", primary_soft: "#f8e0df", danger: "#ef4444" },
    ThemePalette { id: "pink", name: "粉装玉琢", is_dark: false, bg_image: "", primary: "#f1828d", background: "#fef5f6", surface: "#ffffff", surface_alt: "#f4f4f4", text: "#424242", muted: "#9b9b9b", border: "#dedede", primary_soft: "#fdeaec", danger: "#ef4444" },
    ThemePalette { id: "purple", name: "重斤球紫", is_dark: false, bg_image: "", primary: "#9b59b6", background: "#f7f2f9", surface: "#ffffff", surface_alt: "#f4f4f4", text: "#424242", muted: "#9b9b9b", border: "#dedede", primary_soft: "#eee4f3", danger: "#ef4444" },
    ThemePalette { id: "grey", name: "灰常美丽", is_dark: false, bg_image: "", primary: "#6c7a89", background: "#f4f5f6", surface: "#ffffff", surface_alt: "#f4f4f4", text: "#424242", muted: "#9b9b9b", border: "#dedede", primary_soft: "#e7e9ec", danger: "#ef4444" },
    ThemePalette { id: "ming", name: "青出于黑", is_dark: false, bg_image: "", primary: "#336e7b", background: "#eff4f5", surface: "#ffffff", surface_alt: "#f4f4f4", text: "#424242", muted: "#9b9b9b", border: "#dedede", primary_soft: "#dde7e9", danger: "#ef4444" },
    ThemePalette { id: "blue2", name: "清热板蓝", is_dark: false, bg_image: "", primary: "#4f62d0", background: "#f1f2fb", surface: "#ffffff", surface_alt: "#f4f4f4", text: "#424242", muted: "#9b9b9b", border: "#dedede", primary_soft: "#e1e4f7", danger: "#ef4444" },
    ThemePalette { id: "black", name: "黑灯瞎火", is_dark: true, bg_image: "landingMoon.png", primary: "#bebebe", background: "#000000", surface: "#121212", surface_alt: "#616161", text: "#dbdbdb", muted: "#929292", border: "#6b6b6b", primary_soft: "#535353", danger: "#ef4444" },
    ThemePalette { id: "mid_autumn", name: "月里嫦娥", is_dark: false, bg_image: "jqbg.jpg", primary: "#4a3752", background: "#ffffff", surface: "#ffffff", surface_alt: "#f4f4f4", text: "#424242", muted: "#9b9b9b", border: "#dedede", primary_soft: "#e1dde2", danger: "#ef4444" },
    ThemePalette { id: "naruto", name: "木叶之村", is_dark: false, bg_image: "myzcbg.jpg", primary: "#5790a7", background: "#ffffff", surface: "#ffffff", surface_alt: "#f4f4f4", text: "#424242", muted: "#9b9b9b", border: "#dedede", primary_soft: "#e3ecf1", danger: "#ef4444" },
    ThemePalette { id: "china_ink", name: "近墨者黑", is_dark: false, bg_image: "china_ink.jpg", primary: "#2f2f2f", background: "#ffffff", surface: "#ffffff", surface_alt: "#f4f4f4", text: "#424242", muted: "#9b9b9b", border: "#dedede", primary_soft: "#dddddd", danger: "#ef4444" },
    ThemePalette { id: "happy_new_year", name: "新年快乐", is_dark: false, bg_image: "xnkl.png", primary: "#c0392b", background: "#ffffff", surface: "#ffffff", surface_alt: "#f4f4f4", text: "#424242", muted: "#9b9b9b", border: "#dedede", primary_soft: "#f4dddb", danger: "#ef4444" },
];

pub fn find_theme(id: &str) -> Option<&'static ThemePalette> {
    THEMES.iter().find(|t| t.id == id)
}

impl ThemePalette {
    /// 对应原版 `buildActiveThemeColors` 的 `c-main-background`（PageContent 内容层半透明遮罩色）。
    pub fn main_background(&self) -> &'static str {
        match self.id {
            "black" => "rgba(19, 19, 19, 0.95)",
            "mid_autumn" => "rgba(255, 255, 255, 0.9)",
            "naruto" | "china_ink" | "happy_new_year" => "rgba(255, 255, 255, 0.8)",
            _ => "rgb(255, 255, 255)",
        }
    }

    /// 对应原版 `buildActiveThemeColors` 的 `c-content-background`（`c-primary-light-1000`）。
    pub fn content_background(&self) -> &'static str {
        if self.id == "black" { "rgb(49,49,49)" } else { "rgb(255,255,255)" }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn themes_match_b24_theme_count() {
        assert_eq!(THEMES.len(), 16);
        assert_eq!(find_theme("green").unwrap().name, "绿意盎然");
        assert!(find_theme("black").unwrap().is_dark);
    }

    #[test]
    fn resolve_theme_uses_black_in_auto_dark_and_green_fallback() {
        let mut setting = Map::new();
        setting.insert("common.isAutoTheme".into(), Value::Bool(true));
        setting.insert("theme.id".into(), Value::String("blue".into()));
        assert_eq!(resolve_theme(&setting, true).id, "black");
        assert_eq!(resolve_theme(&setting, false).id, "blue");
        setting.insert("theme.id".into(), Value::String("missing".into()));
        assert_eq!(resolve_theme(&setting, false).id, "green");
    }

    #[test]
    fn parse_color_and_page_backgrounds_follow_original_theme_config() {
        let green = find_theme("green").unwrap();
        assert_eq!(green.main_background(), "rgb(255, 255, 255)");
        assert_eq!(green.content_background(), "rgb(255,255,255)");
        let black = find_theme("black").unwrap();
        assert_eq!(black.main_background(), "rgba(19, 19, 19, 0.95)");
        assert_eq!(black.content_background(), "rgb(49,49,49)");
        let ink = find_theme("china_ink").unwrap();
        assert_eq!(ink.main_background(), "rgba(255, 255, 255, 0.8)");
        let mid = find_theme("mid_autumn").unwrap();
        assert_eq!(mid.main_background(), "rgba(255, 255, 255, 0.9)");

        let rgb = parse_color("rgb(77, 175, 124)");
        assert_eq!((rgb.red(), rgb.green(), rgb.blue(), rgb.alpha()), (77, 175, 124, 255));
        let rgba = parse_color("rgba(19, 19, 19, 0.95)");
        assert_eq!((rgba.red(), rgba.green(), rgba.blue(), rgba.alpha()), (19, 19, 19, 242));
        let hex = parse_color("#4daf7c");
        assert_eq!((hex.red(), hex.green(), hex.blue(), hex.alpha()), (77, 175, 124, 255));
        assert_eq!(parse_color("bad").alpha(), 0);
    }
}

use serde_json::{Map, Value};

fn truthy(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0) != 0.0,
        Some(Value::String(s)) => !s.is_empty() && s != "false" && s != "0",
        _ => false,
    }
}

/// 对应原版 `theme/themes/index.ts getTheme()`：
/// 自动亮暗模式开启且系统为深色时固定使用 `black`，否则使用 `theme.id`，缺失时回退 `green`。
pub fn resolve_theme(setting: &Map<String, Value>, system_dark: bool) -> ThemePalette {
    let auto_dark = truthy(setting.get("common.isAutoTheme")) && system_dark;
    let id = if auto_dark {
        "black"
    } else {
        setting.get("theme.id").and_then(Value::as_str).unwrap_or("green")
    };
    *find_theme(id).or_else(|| find_theme("green")).unwrap_or(&THEMES[0])
}


/// 解析原版 themes.ts 的主题色字符串（`#rrggbb`、`rgb(r,g,b)`、`rgba(r,g,b,a)`）为 Slint Color。
pub fn parse_color(value: &str) -> slint::Color {
    let raw = value.trim();
    if let Some(inner) = raw.strip_prefix("rgba(").and_then(|s| s.strip_suffix(')')).or_else(|| raw.strip_prefix("rgb(").and_then(|s| s.strip_suffix(')'))) {
        let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
        if parts.len() == 3 || parts.len() == 4 {
            if let (Ok(r), Ok(g), Ok(b)) = (parts[0].parse::<u8>(), parts[1].parse::<u8>(), parts[2].parse::<u8>()) {
                let a = if parts.len() == 4 { parts[3].parse::<f32>().unwrap_or(1.0) } else { 1.0 };
                return slint::Color::from_argb_u8((a.clamp(0.0, 1.0) * 255.0).round() as u8, r, g, b);
            }
            return slint::Color::from_argb_u8(0, 0, 0, 0);
        }
    }
    let hex = raw.trim_start_matches('#');
    if hex.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&hex[0..2], 16),
            u8::from_str_radix(&hex[2..4], 16),
            u8::from_str_radix(&hex[4..6], 16),
        ) {
            return slint::Color::from_rgb_u8(r, g, b);
        }
    } else if hex.len() == 8 {
        if let (Ok(a), Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&hex[0..2], 16),
            u8::from_str_radix(&hex[2..4], 16),
            u8::from_str_radix(&hex[4..6], 16),
            u8::from_str_radix(&hex[6..8], 16),
        ) {
            return slint::Color::from_argb_u8(a, r, g, b);
        }
    }
    slint::Color::from_argb_u8(0, 0, 0, 0)
}
