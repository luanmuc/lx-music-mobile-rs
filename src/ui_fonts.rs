//! Slint UI 字体注册：Android 端没有可供 fontique 发现的系统 CJK 字体，
//! 未显式注册时中文全部渲染成方块（tofu）。此处把随包字体注册为
//! Slint 全局字体集合的默认 sans-serif / system-ui 字体及 CJK 脚本回退。

use std::sync::Arc;

use slint::fontique_012::fontique;

/// 随包字体：Noto Sans CJK SC Regular（SIL OFL 1.1，许可见
/// `assets/fonts/LICENSE-NotoSansCJK.txt`）。包含拉丁、标点与完整中日韩字库。
pub const BUNDLED_CJK_FONT: &[u8] = include_bytes!("../assets/fonts/NotoSansCJKsc-Regular.otf");

/// 将随包 CJK 字体注册进 Slint 当前字体集合，并设为默认无衬线字体。
///
/// 必须在任何 Slint 组件创建之前调用；重复调用会重复注册，由调用方保证只执行一次。
pub fn ensure_bundled_ui_fonts() {
    let mut collection = slint::fontique_012::shared_collection();
    let fonts = collection.register_fonts(
        fontique::Blob::new(Arc::new(BUNDLED_CJK_FONT)),
        None,
    );
    if fonts.is_empty() {
        log::error!("bundled CJK font failed to register");
        return;
    }
    let family_ids: Vec<fontique::FamilyId> = fonts.iter().map(|(id, _)| *id).collect();
    for generic in [
        fontique::GenericFamily::SansSerif,
        fontique::GenericFamily::SystemUi,
        fontique::GenericFamily::UiSansSerif,
    ] {
        collection.set_generic_families(generic, family_ids.iter().copied());
    }
    for tag in [*b"Hani", *b"Hira", *b"Kana", *b"Hang", *b"Bopo"] {
        collection.append_fallbacks(
            fontique::FallbackKey::new(fontique::Script::from_bytes(tag), None),
            family_ids.iter().copied(),
        );
    }
    log::info!("bundled CJK font registered: {} families", family_ids.len());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_cjk_font_is_valid_and_contains_expected_families() {
        assert!(BUNDLED_CJK_FONT.len() > 1_000_000, "bundled CJK font looks truncated");
        let mut collection = fontique::Collection::new(fontique::CollectionOptions {
            shared: false,
            system_fonts: false,
        });
        let fonts = collection.register_fonts(
            fontique::Blob::new(Arc::new(BUNDLED_CJK_FONT)),
            None,
        );
        assert!(!fonts.is_empty(), "bundled CJK font must parse");
        let names: Vec<&str> = collection.family_names().collect();
        assert!(
            names.iter().any(|name| *name == "Noto Sans CJK SC"),
            "Noto Sans CJK SC missing from {:?}",
            names
        );
    }
}
