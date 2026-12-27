//! 对应原 `src/config/buildNumber.ts` 与 `package.json` 的版本展示口径。
//! CI 在每次编译前覆盖 buildNumber（本地开发为空，展示 1.9.4）。

pub const APP_VERSION: &str = "1.9.4";
pub const BUILD_NUMBER: &str = "";

/// 显示真实构建版本：如 1.9.4-b13（CI 注入 buildNumber）；本地开发为空则显示 1.9.4。
pub fn version_label() -> String {
    if BUILD_NUMBER.is_empty() {
        APP_VERSION.to_string()
    } else {
        format!("{APP_VERSION}-{BUILD_NUMBER}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_build_label_is_plain_version() {
        assert_eq!(version_label(), "1.9.4");
    }
}