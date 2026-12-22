//! 给 AI 看的用法说明：各系统通用的一份，加上现在这个系统的一份。

const COMMON: &str = include_str!("guide/common.md");

#[cfg(windows)]
const SYSTEM: &str = include_str!("guide/windows.md");
#[cfg(target_os = "macos")]
const SYSTEM: &str = include_str!("guide/macos.md");
#[cfg(not(any(windows, target_os = "macos")))]
const SYSTEM: &str = include_str!("guide/linux.md");

/// 拼好的整份说明。
#[must_use]
pub fn text() -> String {
    format!("{}\n\n{}", COMMON.trim(), SYSTEM.trim())
}
