//! 由原版 `src/theme/themes/themes.ts`（B27）提取的内置主题调色板。
//! 所有语义 token 均按原版 `buildActiveThemeColors` 解析（含 `var(...)` 引用与 extInfo 覆盖），
//! 供 Rust 主题状态、ModalContent 与 Slint 全局主题色使用。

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
    pub content_background: &'static str,
    pub main_background: &'static str,
    pub primary_light_100_alpha_100: &'static str,
    pub primary_alpha_900: &'static str,
    pub primary_alpha_800: &'static str,
    pub primary_alpha_600: &'static str,
    pub primary_alpha_100: &'static str,
    pub button_background: &'static str,
    pub button_font: &'static str,
    pub border_background: &'static str,
    pub primary_font_active: &'static str,
    pub primary_alpha_300: &'static str,
    pub primary_alpha_700: &'static str,
    pub primary_light_100: &'static str,
    pub primary_light_100_alpha_800: &'static str,
    pub primary_light_200_alpha_900: &'static str,
    pub primary_light_300_alpha_800: &'static str,
    pub primary_light_400_alpha_200: &'static str,
    pub primary_light_600_alpha_900: &'static str,
    pub primary_light_700_alpha_500: &'static str,
    pub primary_light_900_alpha_200: &'static str,
    pub primary_light_1000: &'static str,
    pub primary_dark_100_alpha_300: &'static str,
    pub primary_dark_100_500: &'static str,
    pub primary_dark_100_600: &'static str,
    pub font_500: &'static str,
    pub font_300: &'static str,
    pub font_label: &'static str,
    pub font_250: &'static str,
    pub font_350: &'static str,
    pub primary_background_hover: &'static str,
    pub badge_primary: &'static str,
    pub badge_secondary: &'static str,
    pub badge_tertiary: &'static str,
}

pub const THEMES: &[ThemePalette] = &[
    ThemePalette { id: "green", name: "绿意盎然", is_dark: false, bg_image: "", primary: "rgb(77, 175, 124)", background: "rgba(255, 255, 255, 1)", surface: "rgb(255,255,255)", surface_alt: "rgba(182, 222, 201, 0.30)", text: "rgb(66,66,66)", muted: "rgb(155,155,155)", border: "rgba(113, 191, 150, 0.30)", primary_soft: "rgba(182, 222, 201, 0.30)", danger: "#e64a4a", content_background: "rgb(255,255,255)", main_background: "rgba(255, 255, 255, 1)", primary_light_100_alpha_100: "rgba(113, 191, 150, 0.90)", primary_alpha_900: "rgba(77, 175, 124, 0.10)", primary_alpha_800: "rgba(77, 175, 124, 0.20)", primary_alpha_600: "rgba(77, 175, 124, 0.40)", primary_alpha_100: "rgba(77, 175, 124, 0.90)", button_background: "rgba(182, 222, 201, 0.30)", button_font: "rgba(77, 175, 124, 0.90)", border_background: "rgba(113, 191, 150, 0.30)", primary_font_active: "rgba(69, 158, 112, 0.80)", primary_alpha_300: "rgba(77, 175, 124, 0.70)", primary_alpha_700: "rgba(77, 175, 124, 0.30)", primary_light_100: "rgb(113,191,150)", primary_light_100_alpha_800: "rgba(113, 191, 150, 0.20)", primary_light_200_alpha_900: "rgba(141, 204, 171, 0.10)", primary_light_300_alpha_800: "rgba(164, 214, 188, 0.20)", primary_light_400_alpha_200: "rgba(182, 222, 201, 0.80)", primary_light_600_alpha_900: "rgba(209, 234, 221, 0.10)", primary_light_700_alpha_500: "rgba(218, 238, 228, 0.50)", primary_light_900_alpha_200: "rgba(231, 244, 237, 0.80)", primary_light_1000: "rgb(255,255,255)", primary_dark_100_alpha_300: "rgba(69, 158, 112, 0.70)", primary_dark_100_500: "rgba(69, 158, 112, 0.50)", primary_dark_100_600: "rgba(69, 158, 112, 0.40)", font_500: "rgb(144,144,144)", font_300: "rgb(188,188,188)", font_label: "rgb(155,155,155)", font_250: "rgb(200,200,200)", font_350: "rgb(177,177,177)", primary_background_hover: "rgba(164, 214, 188, 0.20)", badge_primary: "rgb(77, 175, 124)", badge_secondary: "#4baed5", badge_tertiary: "#e7aa36" },
    ThemePalette { id: "blue", name: "蓝田生玉", is_dark: false, bg_image: "", primary: "rgb(52, 152, 219)", background: "rgba(255, 255, 255, 1)", surface: "rgb(255,255,255)", surface_alt: "rgba(172, 213, 241, 0.30)", text: "rgb(66,66,66)", muted: "rgb(155,155,155)", border: "rgba(93, 173, 226, 0.30)", primary_soft: "rgba(172, 213, 241, 0.30)", danger: "#e64a4a", content_background: "rgb(255,255,255)", main_background: "rgba(255, 255, 255, 1)", primary_light_100_alpha_100: "rgba(93, 173, 226, 0.90)", primary_alpha_900: "rgba(52, 152, 219, 0.10)", primary_alpha_800: "rgba(52, 152, 219, 0.20)", primary_alpha_600: "rgba(52, 152, 219, 0.40)", primary_alpha_100: "rgba(52, 152, 219, 0.90)", button_background: "rgba(172, 213, 241, 0.30)", button_font: "rgba(52, 152, 219, 0.90)", border_background: "rgba(93, 173, 226, 0.30)", primary_font_active: "rgba(47, 137, 197, 0.80)", primary_alpha_300: "rgba(52, 152, 219, 0.70)", primary_alpha_700: "rgba(52, 152, 219, 0.30)", primary_light_100: "rgb(93,173,226)", primary_light_100_alpha_800: "rgba(93, 173, 226, 0.20)", primary_light_200_alpha_900: "rgba(125, 189, 232, 0.10)", primary_light_300_alpha_800: "rgba(151, 202, 237, 0.20)", primary_light_400_alpha_200: "rgba(172, 213, 241, 0.80)", primary_light_600_alpha_900: "rgba(202, 228, 246, 0.10)", primary_light_700_alpha_500: "rgba(213, 233, 248, 0.50)", primary_light_900_alpha_200: "rgba(228, 241, 250, 0.80)", primary_light_1000: "rgb(255,255,255)", primary_dark_100_alpha_300: "rgba(47, 137, 197, 0.70)", primary_dark_100_500: "rgba(47, 137, 197, 0.50)", primary_dark_100_600: "rgba(47, 137, 197, 0.40)", font_500: "rgb(144,144,144)", font_300: "rgb(188,188,188)", font_label: "rgb(155,155,155)", font_250: "rgb(200,200,200)", font_350: "rgb(177,177,177)", primary_background_hover: "rgba(151, 202, 237, 0.20)", badge_primary: "rgb(52, 152, 219)", badge_secondary: "#5cbf9b", badge_tertiary: "#5cbf9b" },
    ThemePalette { id: "blue_plus", name: "蛋雅深蓝", is_dark: false, bg_image: "", primary: "rgb(77, 131, 175)", background: "rgba(255, 255, 255, 1)", surface: "rgb(255,255,255)", surface_alt: "rgba(182, 205, 222, 0.30)", text: "rgb(66,66,66)", muted: "rgb(155,155,155)", border: "rgba(113, 156, 191, 0.30)", primary_soft: "rgba(182, 205, 222, 0.30)", danger: "#e64a4a", content_background: "rgb(255,255,255)", main_background: "rgba(255, 255, 255, 1)", primary_light_100_alpha_100: "rgba(113, 156, 191, 0.90)", primary_alpha_900: "rgba(77, 131, 175, 0.10)", primary_alpha_800: "rgba(77, 131, 175, 0.20)", primary_alpha_600: "rgba(77, 131, 175, 0.40)", primary_alpha_100: "rgba(77, 131, 175, 0.90)", button_background: "rgba(182, 205, 222, 0.30)", button_font: "rgba(77, 131, 175, 0.90)", border_background: "rgba(113, 156, 191, 0.30)", primary_font_active: "rgba(69, 118, 158, 0.80)", primary_alpha_300: "rgba(77, 131, 175, 0.70)", primary_alpha_700: "rgba(77, 131, 175, 0.30)", primary_light_100: "rgb(113,156,191)", primary_light_100_alpha_800: "rgba(113, 156, 191, 0.20)", primary_light_200_alpha_900: "rgba(141, 176, 204, 0.10)", primary_light_300_alpha_800: "rgba(164, 192, 214, 0.20)", primary_light_400_alpha_200: "rgba(182, 205, 222, 0.80)", primary_light_600_alpha_900: "rgba(209, 223, 234, 0.10)", primary_light_700_alpha_500: "rgba(218, 229, 238, 0.50)", primary_light_900_alpha_200: "rgba(231, 238, 244, 0.80)", primary_light_1000: "rgb(255,255,255)", primary_dark_100_alpha_300: "rgba(69, 118, 158, 0.70)", primary_dark_100_500: "rgba(69, 118, 158, 0.50)", primary_dark_100_600: "rgba(69, 118, 158, 0.40)", font_500: "rgb(144,144,144)", font_300: "rgb(188,188,188)", font_label: "rgb(155,155,155)", font_250: "rgb(200,200,200)", font_350: "rgb(177,177,177)", primary_background_hover: "rgba(164, 192, 214, 0.20)", badge_primary: "rgb(77, 131, 175)", badge_secondary: "rgba(67, 151, 171, 1)", badge_tertiary: "rgba(54, 196, 231, 1)" },
    ThemePalette { id: "orange", name: "橙黄橘绿", is_dark: false, bg_image: "", primary: "rgb(245, 171, 53)", background: "rgba(255, 255, 255, 1)", surface: "rgb(255,255,255)", surface_alt: "rgba(251, 221, 172, 0.30)", text: "rgb(66,66,66)", muted: "rgb(155,155,155)", border: "rgba(247, 188, 93, 0.30)", primary_soft: "rgba(251, 221, 172, 0.30)", danger: "#e64a4a", content_background: "rgb(255,255,255)", main_background: "rgba(255, 255, 255, 1)", primary_light_100_alpha_100: "rgba(247, 188, 93, 0.90)", primary_alpha_900: "rgba(245, 171, 53, 0.10)", primary_alpha_800: "rgba(245, 171, 53, 0.20)", primary_alpha_600: "rgba(245, 171, 53, 0.40)", primary_alpha_100: "rgba(245, 171, 53, 0.90)", button_background: "rgba(251, 221, 172, 0.30)", button_font: "rgba(245, 171, 53, 0.90)", border_background: "rgba(247, 188, 93, 0.30)", primary_font_active: "rgba(221, 154, 48, 0.80)", primary_alpha_300: "rgba(245, 171, 53, 0.70)", primary_alpha_700: "rgba(245, 171, 53, 0.30)", primary_light_100: "rgb(247,188,93)", primary_light_100_alpha_800: "rgba(247, 188, 93, 0.20)", primary_light_200_alpha_900: "rgba(249, 201, 125, 0.10)", primary_light_300_alpha_800: "rgba(250, 212, 151, 0.20)", primary_light_400_alpha_200: "rgba(251, 221, 172, 0.80)", primary_light_600_alpha_900: "rgba(253, 233, 202, 0.10)", primary_light_700_alpha_500: "rgba(253, 237, 213, 0.50)", primary_light_900_alpha_200: "rgba(253, 244, 228, 0.80)", primary_light_1000: "rgb(255,255,255)", primary_dark_100_alpha_300: "rgba(221, 154, 48, 0.70)", primary_dark_100_500: "rgba(221, 154, 48, 0.50)", primary_dark_100_600: "rgba(221, 154, 48, 0.40)", font_500: "rgb(144,144,144)", font_300: "rgb(188,188,188)", font_label: "rgb(155,155,155)", font_250: "rgb(200,200,200)", font_350: "rgb(177,177,177)", primary_background_hover: "rgba(250, 212, 151, 0.20)", badge_primary: "rgb(245, 171, 53)", badge_secondary: "#9ed458", badge_tertiary: "#9ed458" },
    ThemePalette { id: "brown", name: "泥牛入海", is_dark: false, bg_image: "", primary: "rgba(188, 128, 68, 1)", background: "rgba(255, 255, 255, 1)", surface: "rgba(255,255,255, 1)", surface_alt: "rgba(228, 202, 178, 0.30)", text: "rgb(66,66,66)", muted: "rgb(155,155,155)", border: "rgba(201, 153, 105, 0.30)", primary_soft: "rgba(228, 202, 178, 0.30)", danger: "#e64a4a", content_background: "rgba(255,255,255, 1)", main_background: "rgba(255, 255, 255, 1)", primary_light_100_alpha_100: "rgba(201, 153, 105, 0.90)", primary_alpha_900: "rgba(188, 128, 68, 0.10)", primary_alpha_800: "rgba(188, 128, 68, 0.20)", primary_alpha_600: "rgba(188, 128, 68, 0.40)", primary_alpha_100: "rgba(188, 128, 68, 0.90)", button_background: "rgba(228, 202, 178, 0.30)", button_font: "rgba(188, 128, 68, 0.90)", border_background: "rgba(201, 153, 105, 0.30)", primary_font_active: "rgba(169, 115, 61, 0.80)", primary_alpha_300: "rgba(188, 128, 68, 0.70)", primary_alpha_700: "rgba(188, 128, 68, 0.30)", primary_light_100: "rgba(201,153,105, 1)", primary_light_100_alpha_800: "rgba(201, 153, 105, 0.20)", primary_light_200_alpha_900: "rgba(212, 173, 135, 0.10)", primary_light_300_alpha_800: "rgba(221, 189, 159, 0.20)", primary_light_400_alpha_200: "rgba(228, 202, 178, 0.80)", primary_light_600_alpha_900: "rgba(237, 221, 205, 0.10)", primary_light_700_alpha_500: "rgba(241, 228, 215, 0.50)", primary_light_900_alpha_200: "rgba(246, 237, 229, 0.80)", primary_light_1000: "rgba(255,255,255, 1)", primary_dark_100_alpha_300: "rgba(169, 115, 61, 0.70)", primary_dark_100_500: "rgba(169, 115, 61, 0.50)", primary_dark_100_600: "rgba(169, 115, 61, 0.40)", font_500: "rgb(144,144,144)", font_300: "rgb(188,188,188)", font_label: "rgb(155,155,155)", font_250: "rgb(200,200,200)", font_350: "rgb(177,177,177)", primary_background_hover: "rgba(221, 189, 159, 0.20)", badge_primary: "rgba(188, 128, 68, 1)", badge_secondary: "#483472", badge_tertiary: "#647D39" },
    ThemePalette { id: "red", name: "热情似火", is_dark: false, bg_image: "", primary: "rgb(214, 69, 65)", background: "rgba(255, 255, 255, 1)", surface: "rgb(255,255,255)", surface_alt: "rgba(238, 179, 177, 0.30)", text: "rgb(66,66,66)", muted: "rgb(155,155,155)", border: "rgba(222, 106, 103, 0.30)", primary_soft: "rgba(238, 179, 177, 0.30)", danger: "#e64a4a", content_background: "rgb(255,255,255)", main_background: "rgba(255, 255, 255, 1)", primary_light_100_alpha_100: "rgba(222, 106, 103, 0.90)", primary_alpha_900: "rgba(214, 69, 65, 0.10)", primary_alpha_800: "rgba(214, 69, 65, 0.20)", primary_alpha_600: "rgba(214, 69, 65, 0.40)", primary_alpha_100: "rgba(214, 69, 65, 0.90)", button_background: "rgba(238, 179, 177, 0.30)", button_font: "rgba(214, 69, 65, 0.90)", border_background: "rgba(222, 106, 103, 0.30)", primary_font_active: "rgba(193, 62, 59, 0.80)", primary_alpha_300: "rgba(214, 69, 65, 0.70)", primary_alpha_700: "rgba(214, 69, 65, 0.30)", primary_light_100: "rgb(222,106,103)", primary_light_100_alpha_800: "rgba(222, 106, 103, 0.20)", primary_light_200_alpha_900: "rgba(229, 136, 133, 0.10)", primary_light_300_alpha_800: "rgba(234, 160, 157, 0.20)", primary_light_400_alpha_200: "rgba(238, 179, 177, 0.80)", primary_light_600_alpha_900: "rgba(244, 206, 205, 0.10)", primary_light_700_alpha_500: "rgba(246, 216, 215, 0.50)", primary_light_900_alpha_200: "rgba(249, 230, 229, 0.80)", primary_light_1000: "rgb(255,255,255)", primary_dark_100_alpha_300: "rgba(193, 62, 59, 0.70)", primary_dark_100_500: "rgba(193, 62, 59, 0.50)", primary_dark_100_600: "rgba(193, 62, 59, 0.40)", font_500: "rgb(144,144,144)", font_300: "rgb(188,188,188)", font_label: "rgb(155,155,155)", font_250: "rgb(200,200,200)", font_350: "rgb(177,177,177)", primary_background_hover: "rgba(234, 160, 157, 0.20)", badge_primary: "rgb(214, 69, 65)", badge_secondary: "#dfbb6b", badge_tertiary: "#dfbb6b" },
    ThemePalette { id: "pink", name: "粉装玉琢", is_dark: false, bg_image: "", primary: "rgb(241, 130, 141)", background: "rgba(255, 255, 255, 1)", surface: "rgb(255,255,255)", surface_alt: "rgba(249, 204, 209, 0.30)", text: "rgb(66,66,66)", muted: "rgb(155,155,155)", border: "rgba(244, 155, 164, 0.30)", primary_soft: "rgba(249, 204, 209, 0.30)", danger: "#e64a4a", content_background: "rgb(255,255,255)", main_background: "rgba(255, 255, 255, 1)", primary_light_100_alpha_100: "rgba(244, 155, 164, 0.90)", primary_alpha_900: "rgba(241, 130, 141, 0.10)", primary_alpha_800: "rgba(241, 130, 141, 0.20)", primary_alpha_600: "rgba(241, 130, 141, 0.40)", primary_alpha_100: "rgba(241, 130, 141, 0.90)", button_background: "rgba(249, 204, 209, 0.30)", button_font: "rgba(241, 130, 141, 0.90)", border_background: "rgba(244, 155, 164, 0.30)", primary_font_active: "rgba(217, 117, 127, 0.80)", primary_alpha_300: "rgba(241, 130, 141, 0.70)", primary_alpha_700: "rgba(241, 130, 141, 0.30)", primary_light_100: "rgb(244,155,164)", primary_light_100_alpha_800: "rgba(244, 155, 164, 0.20)", primary_light_200_alpha_900: "rgba(246, 175, 182, 0.10)", primary_light_300_alpha_800: "rgba(248, 191, 197, 0.20)", primary_light_400_alpha_200: "rgba(249, 204, 209, 0.80)", primary_light_600_alpha_900: "rgba(251, 222, 225, 0.10)", primary_light_700_alpha_500: "rgba(252, 229, 231, 0.50)", primary_light_900_alpha_200: "rgba(253, 238, 240, 0.80)", primary_light_1000: "rgb(255,255,255)", primary_dark_100_alpha_300: "rgba(217, 117, 127, 0.70)", primary_dark_100_500: "rgba(217, 117, 127, 0.50)", primary_dark_100_600: "rgba(217, 117, 127, 0.40)", font_500: "rgb(144,144,144)", font_300: "rgb(188,188,188)", font_label: "rgb(155,155,155)", font_250: "rgb(200,200,200)", font_350: "rgb(177,177,177)", primary_background_hover: "rgba(248, 191, 197, 0.20)", badge_primary: "rgb(241, 130, 141)", badge_secondary: "#f5b684", badge_tertiary: "#f5b684" },
    ThemePalette { id: "purple", name: "重斤球紫", is_dark: false, bg_image: "", primary: "rgb(155, 89, 182)", background: "rgba(255, 255, 255, 1)", surface: "rgb(255,255,255)", surface_alt: "rgba(214, 187, 225, 0.30)", text: "rgb(66,66,66)", muted: "rgb(155,155,155)", border: "rgba(175, 122, 197, 0.30)", primary_soft: "rgba(214, 187, 225, 0.30)", danger: "#e64a4a", content_background: "rgb(255,255,255)", main_background: "rgba(255, 255, 255, 1)", primary_light_100_alpha_100: "rgba(175, 122, 197, 0.90)", primary_alpha_900: "rgba(155, 89, 182, 0.10)", primary_alpha_800: "rgba(155, 89, 182, 0.20)", primary_alpha_600: "rgba(155, 89, 182, 0.40)", primary_alpha_100: "rgba(155, 89, 182, 0.90)", button_background: "rgba(214, 187, 225, 0.30)", button_font: "rgba(155, 89, 182, 0.90)", border_background: "rgba(175, 122, 197, 0.30)", primary_font_active: "rgba(140, 80, 164, 0.80)", primary_alpha_300: "rgba(155, 89, 182, 0.70)", primary_alpha_700: "rgba(155, 89, 182, 0.30)", primary_light_100: "rgb(175,122,197)", primary_light_100_alpha_800: "rgba(175, 122, 197, 0.20)", primary_light_200_alpha_900: "rgba(191, 149, 209, 0.10)", primary_light_300_alpha_800: "rgba(204, 170, 218, 0.20)", primary_light_400_alpha_200: "rgba(214, 187, 225, 0.80)", primary_light_600_alpha_900: "rgba(229, 212, 236, 0.10)", primary_light_700_alpha_500: "rgba(234, 221, 240, 0.50)", primary_light_900_alpha_200: "rgba(241, 233, 245, 0.80)", primary_light_1000: "rgb(255,255,255)", primary_dark_100_alpha_300: "rgba(140, 80, 164, 0.70)", primary_dark_100_500: "rgba(140, 80, 164, 0.50)", primary_dark_100_600: "rgba(140, 80, 164, 0.40)", font_500: "rgb(144,144,144)", font_300: "rgb(188,188,188)", font_label: "rgb(155,155,155)", font_250: "rgb(200,200,200)", font_350: "rgb(177,177,177)", primary_background_hover: "rgba(204, 170, 218, 0.20)", badge_primary: "rgb(155, 89, 182)", badge_secondary: "#e5a39f", badge_tertiary: "#e5a39f" },
    ThemePalette { id: "grey", name: "灰常美丽", is_dark: false, bg_image: "", primary: "rgb(108, 122, 137)", background: "rgba(255, 255, 255, 1)", surface: "rgb(255,255,255)", surface_alt: "rgba(195, 201, 207, 0.30)", text: "rgb(66,66,66)", muted: "rgb(155,155,155)", border: "rgba(137, 149, 161, 0.30)", primary_soft: "rgba(195, 201, 207, 0.30)", danger: "#e64a4a", content_background: "rgb(255,255,255)", main_background: "rgba(255, 255, 255, 1)", primary_light_100_alpha_100: "rgba(137, 149, 161, 0.90)", primary_alpha_900: "rgba(108, 122, 137, 0.10)", primary_alpha_800: "rgba(108, 122, 137, 0.20)", primary_alpha_600: "rgba(108, 122, 137, 0.40)", primary_alpha_100: "rgba(108, 122, 137, 0.90)", button_background: "rgba(195, 201, 207, 0.30)", button_font: "rgba(108, 122, 137, 0.90)", border_background: "rgba(137, 149, 161, 0.30)", primary_font_active: "rgba(97, 110, 123, 0.80)", primary_alpha_300: "rgba(108, 122, 137, 0.70)", primary_alpha_700: "rgba(108, 122, 137, 0.30)", primary_light_100: "rgb(137,149,161)", primary_light_100_alpha_800: "rgba(137, 149, 161, 0.20)", primary_light_200_alpha_900: "rgba(161, 170, 180, 0.10)", primary_light_300_alpha_800: "rgba(180, 187, 195, 0.20)", primary_light_400_alpha_200: "rgba(195, 201, 207, 0.80)", primary_light_600_alpha_900: "rgba(217, 221, 225, 0.10)", primary_light_700_alpha_500: "rgba(225, 228, 231, 0.50)", primary_light_900_alpha_200: "rgba(236, 237, 240, 0.80)", primary_light_1000: "rgb(255,255,255)", primary_dark_100_alpha_300: "rgba(97, 110, 123, 0.70)", primary_dark_100_500: "rgba(97, 110, 123, 0.50)", primary_dark_100_600: "rgba(97, 110, 123, 0.40)", font_500: "rgb(144,144,144)", font_300: "rgb(188,188,188)", font_label: "rgb(155,155,155)", font_250: "rgb(200,200,200)", font_350: "rgb(177,177,177)", primary_background_hover: "rgba(180, 187, 195, 0.20)", badge_primary: "rgb(108, 122, 137)", badge_secondary: "#b19b9f", badge_tertiary: "#b19b9f" },
    ThemePalette { id: "ming", name: "青出于黑", is_dark: false, bg_image: "", primary: "rgb(51, 110, 123)", background: "rgba(255, 255, 255, 1)", surface: "rgb(255,255,255)", surface_alt: "rgba(172, 196, 201, 0.30)", text: "rgb(66,66,66)", muted: "rgb(155,155,155)", border: "rgba(92, 139, 149, 0.30)", primary_soft: "rgba(172, 196, 201, 0.30)", danger: "#e64a4a", content_background: "rgb(255,255,255)", main_background: "rgba(255, 255, 255, 1)", primary_light_100_alpha_100: "rgba(92, 139, 149, 0.90)", primary_alpha_900: "rgba(51, 110, 123, 0.10)", primary_alpha_800: "rgba(51, 110, 123, 0.20)", primary_alpha_600: "rgba(51, 110, 123, 0.40)", primary_alpha_100: "rgba(51, 110, 123, 0.90)", button_background: "rgba(172, 196, 201, 0.30)", button_font: "rgba(51, 110, 123, 0.90)", border_background: "rgba(92, 139, 149, 0.30)", primary_font_active: "rgba(46, 99, 111, 0.80)", primary_alpha_300: "rgba(51, 110, 123, 0.70)", primary_alpha_700: "rgba(51, 110, 123, 0.30)", primary_light_100: "rgb(92,139,149)", primary_light_100_alpha_800: "rgba(92, 139, 149, 0.20)", primary_light_200_alpha_900: "rgba(125, 162, 170, 0.10)", primary_light_300_alpha_800: "rgba(151, 181, 187, 0.20)", primary_light_400_alpha_200: "rgba(172, 196, 201, 0.80)", primary_light_600_alpha_900: "rgba(202, 217, 221, 0.10)", primary_light_700_alpha_500: "rgba(213, 225, 228, 0.50)", primary_light_900_alpha_200: "rgba(228, 236, 237, 0.80)", primary_light_1000: "rgb(255,255,255)", primary_dark_100_alpha_300: "rgba(46, 99, 111, 0.70)", primary_dark_100_500: "rgba(46, 99, 111, 0.50)", primary_dark_100_600: "rgba(46, 99, 111, 0.40)", font_500: "rgb(144,144,144)", font_300: "rgb(188,188,188)", font_label: "rgb(155,155,155)", font_250: "rgb(200,200,200)", font_350: "rgb(177,177,177)", primary_background_hover: "rgba(151, 181, 187, 0.20)", badge_primary: "rgb(51, 110, 123)", badge_secondary: "#6376a2", badge_tertiary: "#6376a2" },
    ThemePalette { id: "blue2", name: "清热板蓝", is_dark: false, bg_image: "", primary: "rgb(79, 98, 208)", background: "rgba(255, 255, 255, 1)", surface: "rgb(255,255,255)", surface_alt: "rgba(183, 190, 236, 0.30)", text: "rgb(66,66,66)", muted: "rgb(155,155,155)", border: "rgba(114, 129, 217, 0.30)", primary_soft: "rgba(183, 190, 236, 0.30)", danger: "#e64a4a", content_background: "rgb(255,255,255)", main_background: "rgba(255, 255, 255, 1)", primary_light_100_alpha_100: "rgba(114, 129, 217, 0.90)", primary_alpha_900: "rgba(79, 98, 208, 0.10)", primary_alpha_800: "rgba(79, 98, 208, 0.20)", primary_alpha_600: "rgba(79, 98, 208, 0.40)", primary_alpha_100: "rgba(79, 98, 208, 0.90)", button_background: "rgba(183, 190, 236, 0.30)", button_font: "rgba(79, 98, 208, 0.90)", border_background: "rgba(114, 129, 217, 0.30)", primary_font_active: "rgba(71, 88, 187, 0.80)", primary_alpha_300: "rgba(79, 98, 208, 0.70)", primary_alpha_700: "rgba(79, 98, 208, 0.30)", primary_light_100: "rgb(114,129,217)", primary_light_100_alpha_800: "rgba(114, 129, 217, 0.20)", primary_light_200_alpha_900: "rgba(142, 154, 225, 0.10)", primary_light_300_alpha_800: "rgba(165, 174, 231, 0.20)", primary_light_400_alpha_200: "rgba(183, 190, 236, 0.80)", primary_light_600_alpha_900: "rgba(209, 213, 243, 0.10)", primary_light_700_alpha_500: "rgba(218, 221, 245, 0.50)", primary_light_900_alpha_200: "rgba(231, 233, 249, 0.80)", primary_light_1000: "rgb(255,255,255)", primary_dark_100_alpha_300: "rgba(71, 88, 187, 0.70)", primary_dark_100_500: "rgba(71, 88, 187, 0.50)", primary_dark_100_600: "rgba(71, 88, 187, 0.40)", font_500: "rgb(144,144,144)", font_300: "rgb(188,188,188)", font_label: "rgb(155,155,155)", font_250: "rgb(200,200,200)", font_350: "rgb(177,177,177)", primary_background_hover: "rgba(165, 174, 231, 0.20)", badge_primary: "rgb(79, 98, 208)", badge_secondary: "#b080db", badge_tertiary: "#b080db" },
    ThemePalette { id: "black", name: "黑灯瞎火", is_dark: true, bg_image: "landingMoon.png", primary: "rgb(190, 190, 190)", background: "rgba(19, 19, 19, 0.95)", surface: "rgb(49,49,49)", surface_alt: "rgba(125, 125, 125, 0.30)", text: "rgb(219,219,219)", muted: "rgb(146,146,146)", border: "rgba(171, 171, 171, 0.30)", primary_soft: "rgba(125, 125, 125, 0.30)", danger: "#e64a4a", content_background: "rgb(49,49,49)", main_background: "rgba(19, 19, 19, 0.95)", primary_light_100_alpha_100: "rgba(171, 171, 171, 0.90)", primary_alpha_900: "rgba(190, 190, 190, 0.10)", primary_alpha_800: "rgba(190, 190, 190, 0.20)", primary_alpha_600: "rgba(190, 190, 190, 0.40)", primary_alpha_100: "rgba(190, 190, 190, 0.90)", button_background: "rgba(125, 125, 125, 0.30)", button_font: "rgba(190, 190, 190, 0.90)", border_background: "rgba(171, 171, 171, 0.30)", primary_font_active: "rgba(203, 203, 203, 0.80)", primary_alpha_300: "rgba(190, 190, 190, 0.70)", primary_alpha_700: "rgba(190, 190, 190, 0.30)", primary_light_100: "rgb(171,171,171)", primary_light_100_alpha_800: "rgba(171, 171, 171, 0.20)", primary_light_200_alpha_900: "rgba(154, 154, 154, 0.10)", primary_light_300_alpha_800: "rgba(139, 139, 139, 0.20)", primary_light_400_alpha_200: "rgba(125, 125, 125, 0.80)", primary_light_600_alpha_900: "rgba(102, 102, 102, 0.10)", primary_light_700_alpha_500: "rgba(92, 92, 92, 0.50)", primary_light_900_alpha_200: "rgba(75, 75, 75, 0.80)", primary_light_1000: "rgb(49,49,49)", primary_dark_100_alpha_300: "rgba(203, 203, 203, 0.70)", primary_dark_100_500: "rgba(203, 203, 203, 0.50)", primary_dark_100_600: "rgba(203, 203, 203, 0.40)", font_500: "rgb(154,154,154)", font_300: "rgb(125,125,125)", font_label: "rgb(146,146,146)", font_250: "rgb(119,119,119)", font_350: "rgb(132,132,132)", primary_background_hover: "rgba(139, 139, 139, 0.20)", badge_primary: "rgb(213,213,213)", badge_secondary: "rgb(190, 190, 190)", badge_tertiary: "rgb(221,221,221)" },
    ThemePalette { id: "mid_autumn", name: "月里嫦娥", is_dark: false, bg_image: "jqbg.jpg", primary: "rgb(74, 55, 82)", background: "rgba(255, 255, 255, 0.9)", surface: "rgb(255,255,255)", surface_alt: "rgba(181, 173, 185, 0.30)", text: "rgb(66,66,66)", muted: "rgb(155,155,155)", border: "rgba(110, 95, 117, 0.30)", primary_soft: "rgba(181, 173, 185, 0.30)", danger: "#e64a4a", content_background: "rgb(255,255,255)", main_background: "rgba(255, 255, 255, 0.9)", primary_light_100_alpha_100: "rgba(110, 95, 117, 0.90)", primary_alpha_900: "rgba(74, 55, 82, 0.10)", primary_alpha_800: "rgba(74, 55, 82, 0.20)", primary_alpha_600: "rgba(74, 55, 82, 0.40)", primary_alpha_100: "rgba(74, 55, 82, 0.90)", button_background: "rgba(181, 173, 185, 0.30)", button_font: "rgba(74, 55, 82, 0.90)", border_background: "rgba(110, 95, 117, 0.30)", primary_font_active: "rgba(67, 50, 74, 0.80)", primary_alpha_300: "rgba(74, 55, 82, 0.70)", primary_alpha_700: "rgba(74, 55, 82, 0.30)", primary_light_100: "rgb(110,95,117)", primary_light_100_alpha_800: "rgba(110, 95, 117, 0.20)", primary_light_200_alpha_900: "rgba(139, 127, 145, 0.10)", primary_light_300_alpha_800: "rgba(162, 153, 167, 0.20)", primary_light_400_alpha_200: "rgba(181, 173, 185, 0.80)", primary_light_600_alpha_900: "rgba(208, 202, 210, 0.10)", primary_light_700_alpha_500: "rgba(217, 213, 219, 0.50)", primary_light_900_alpha_200: "rgba(231, 228, 232, 0.80)", primary_light_1000: "rgb(255,255,255)", primary_dark_100_alpha_300: "rgba(67, 50, 74, 0.70)", primary_dark_100_500: "rgba(67, 50, 74, 0.50)", primary_dark_100_600: "rgba(67, 50, 74, 0.40)", font_500: "rgb(144,144,144)", font_300: "rgb(188,188,188)", font_label: "rgb(155,155,155)", font_250: "rgb(200,200,200)", font_350: "rgb(177,177,177)", primary_background_hover: "rgba(162, 153, 167, 0.20)", badge_primary: "rgb(74, 55, 82)", badge_secondary: "#af9479", badge_tertiary: "#af9479" },
    ThemePalette { id: "naruto", name: "木叶之村", is_dark: false, bg_image: "myzcbg.jpg", primary: "rgb(87, 144, 167)", background: "rgba(255, 255, 255, 0.8)", surface: "rgb(255,255,255)", surface_alt: "rgba(186, 209, 219, 0.30)", text: "rgb(66,66,66)", muted: "rgb(155,155,155)", border: "rgba(121, 166, 185, 0.30)", primary_soft: "rgba(186, 209, 219, 0.30)", danger: "#e64a4a", content_background: "rgb(255,255,255)", main_background: "rgba(255, 255, 255, 0.8)", primary_light_100_alpha_100: "rgba(121, 166, 185, 0.90)", primary_alpha_900: "rgba(87, 144, 167, 0.10)", primary_alpha_800: "rgba(87, 144, 167, 0.20)", primary_alpha_600: "rgba(87, 144, 167, 0.40)", primary_alpha_100: "rgba(87, 144, 167, 0.90)", button_background: "rgba(186, 209, 219, 0.30)", button_font: "rgba(87, 144, 167, 0.90)", border_background: "rgba(121, 166, 185, 0.30)", primary_font_active: "rgba(78, 130, 150, 0.80)", primary_alpha_300: "rgba(87, 144, 167, 0.70)", primary_alpha_700: "rgba(87, 144, 167, 0.30)", primary_light_100: "rgb(121,166,185)", primary_light_100_alpha_800: "rgba(121, 166, 185, 0.20)", primary_light_200_alpha_900: "rgba(148, 184, 199, 0.10)", primary_light_300_alpha_800: "rgba(169, 198, 210, 0.20)", primary_light_400_alpha_200: "rgba(186, 209, 219, 0.80)", primary_light_600_alpha_900: "rgba(211, 225, 232, 0.10)", primary_light_700_alpha_500: "rgba(220, 231, 237, 0.50)", primary_light_900_alpha_200: "rgba(233, 240, 244, 0.80)", primary_light_1000: "rgb(255,255,255)", primary_dark_100_alpha_300: "rgba(78, 130, 150, 0.70)", primary_dark_100_500: "rgba(78, 130, 150, 0.50)", primary_dark_100_600: "rgba(78, 130, 150, 0.40)", font_500: "rgb(144,144,144)", font_300: "rgb(188,188,188)", font_label: "rgb(155,155,155)", font_250: "rgb(200,200,200)", font_350: "rgb(177,177,177)", primary_background_hover: "rgba(169, 198, 210, 0.20)", badge_primary: "rgb(87, 144, 167)", badge_secondary: "rgb(121,166,185)", badge_tertiary: "rgb(121,166,185)" },
    ThemePalette { id: "china_ink", name: "近墨者黑", is_dark: false, bg_image: "china_ink.jpg", primary: "rgba(47, 47, 47, 1)", background: "rgba(255, 255, 255, 0.8)", surface: "rgba(255,255,255, 1)", surface_alt: "rgba(170, 170, 170, 0.30)", text: "rgb(66,66,66)", muted: "rgb(155,155,155)", border: "rgba(89, 89, 89, 0.30)", primary_soft: "rgba(170, 170, 170, 0.30)", danger: "#e64a4a", content_background: "rgba(255,255,255, 1)", main_background: "rgba(255, 255, 255, 0.8)", primary_light_100_alpha_100: "rgba(89, 89, 89, 0.90)", primary_alpha_900: "rgba(47, 47, 47, 0.10)", primary_alpha_800: "rgba(47, 47, 47, 0.20)", primary_alpha_600: "rgba(47, 47, 47, 0.40)", primary_alpha_100: "rgba(47, 47, 47, 0.90)", button_background: "rgba(170, 170, 170, 0.30)", button_font: "rgba(47, 47, 47, 0.90)", border_background: "rgba(89, 89, 89, 0.30)", primary_font_active: "rgba(42, 42, 42, 0.80)", primary_alpha_300: "rgba(47, 47, 47, 0.70)", primary_alpha_700: "rgba(47, 47, 47, 0.30)", primary_light_100: "rgba(89,89,89, 1)", primary_light_100_alpha_800: "rgba(89, 89, 89, 0.20)", primary_light_200_alpha_900: "rgba(122, 122, 122, 0.10)", primary_light_300_alpha_800: "rgba(149, 149, 149, 0.20)", primary_light_400_alpha_200: "rgba(170, 170, 170, 0.80)", primary_light_600_alpha_900: "rgba(201, 201, 201, 0.10)", primary_light_700_alpha_500: "rgba(212, 212, 212, 0.50)", primary_light_900_alpha_200: "rgba(228, 228, 228, 0.80)", primary_light_1000: "rgba(255,255,255, 1)", primary_dark_100_alpha_300: "rgba(42, 42, 42, 0.70)", primary_dark_100_500: "rgba(42, 42, 42, 0.50)", primary_dark_100_600: "rgba(42, 42, 42, 0.40)", font_500: "rgb(144,144,144)", font_300: "rgb(188,188,188)", font_label: "rgb(155,155,155)", font_250: "rgb(200,200,200)", font_350: "rgb(177,177,177)", primary_background_hover: "rgba(149, 149, 149, 0.20)", badge_primary: "rgba(137, 70, 70, 1)", badge_secondary: "rgba(67, 139, 65, 1)", badge_tertiary: "rgba(132, 135, 65, 1)" },
    ThemePalette { id: "happy_new_year", name: "新年快乐", is_dark: false, bg_image: "xnkl.png", primary: "rgb(192, 57, 43)", background: "rgba(255, 255, 255, 0.8)", surface: "rgb(255,255,255)", surface_alt: "rgba(229, 174, 168, 0.30)", text: "rgb(66,66,66)", muted: "rgb(155,155,155)", border: "rgba(205, 97, 85, 0.30)", primary_soft: "rgba(229, 174, 168, 0.30)", danger: "#e64a4a", content_background: "rgb(255,255,255)", main_background: "rgba(255, 255, 255, 0.8)", primary_light_100_alpha_100: "rgba(205, 97, 85, 0.90)", primary_alpha_900: "rgba(192, 57, 43, 0.10)", primary_alpha_800: "rgba(192, 57, 43, 0.20)", primary_alpha_600: "rgba(192, 57, 43, 0.40)", primary_alpha_100: "rgba(192, 57, 43, 0.90)", button_background: "rgba(229, 174, 168, 0.30)", button_font: "rgba(192, 57, 43, 0.90)", border_background: "rgba(205, 97, 85, 0.30)", primary_font_active: "rgba(173, 51, 39, 0.80)", primary_alpha_300: "rgba(192, 57, 43, 0.70)", primary_alpha_700: "rgba(192, 57, 43, 0.30)", primary_light_100: "rgb(205,97,85)", primary_light_100_alpha_800: "rgba(205, 97, 85, 0.20)", primary_light_200_alpha_900: "rgba(215, 129, 119, 0.10)", primary_light_300_alpha_800: "rgba(223, 154, 146, 0.20)", primary_light_400_alpha_200: "rgba(229, 174, 168, 0.80)", primary_light_600_alpha_900: "rgba(238, 203, 199, 0.10)", primary_light_700_alpha_500: "rgba(241, 213, 210, 0.50)", primary_light_900_alpha_200: "rgba(246, 228, 226, 0.80)", primary_light_1000: "rgb(255,255,255)", primary_dark_100_alpha_300: "rgba(173, 51, 39, 0.70)", primary_dark_100_500: "rgba(173, 51, 39, 0.50)", primary_dark_100_600: "rgba(173, 51, 39, 0.40)", font_500: "rgb(144,144,144)", font_300: "rgb(188,188,188)", font_label: "rgb(155,155,155)", font_250: "rgb(200,200,200)", font_350: "rgb(177,177,177)", primary_background_hover: "rgba(223, 154, 146, 0.20)", badge_primary: "#7fb575", badge_secondary: "#dfbb6b", badge_tertiary: "rgb(205,97,85)" },
];

pub fn find_theme(id: &str) -> Option<&'static ThemePalette> {
    THEMES.iter().find(|t| t.id == id)
}

impl ThemePalette {
    /// 对应原版 `buildActiveThemeColors` 的 `c-main-background`（PageContent 内容层半透明遮罩色）。
    pub fn main_background(&self) -> &'static str { self.main_background }

    /// 对应原版 `buildActiveThemeColors` 的 `c-content-background`（`c-primary-light-1000`）。
    pub fn content_background(&self) -> &'static str { self.content_background }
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
        assert_eq!(green.main_background(), "rgba(255, 255, 255, 1)");
        assert_eq!(green.content_background(), "rgb(255,255,255)");
        assert_eq!(green.border_background, "rgba(113, 191, 150, 0.30)");
        assert_eq!(green.button_background, "rgba(182, 222, 201, 0.30)");
        assert_eq!(green.button_font, "rgba(77, 175, 124, 0.90)");
        assert_eq!(green.primary_light_100_alpha_100, "rgba(113, 191, 150, 0.90)");
        assert_eq!(green.primary_alpha_900, "rgba(77, 175, 124, 0.10)");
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
