//! 这台电脑用哪一种后端。shorinniri（SHORiN-KiWATA 的 niri 分支）自带代理席位：自己的一套指针和键盘，后台能力比 Cua 在 Wayland
//! 上强，有它就用它。其余的桌面用 Cua Driver，官方的 niri 也是。

use std::process::Command;
use std::time::Duration;

use serde_json::Value;

use crate::launch::run_within;

/// 问 niri 最多等多久。这一步在和核心握手之前做，握手一共只有 10 秒。
const PROBE: Duration = Duration::from_secs(2);

/// shorinniri 的版本号里都有这一段。数字和官方的一样，不能拿来分。
const MARK: &str = "-shorin";

/// 谁来操作桌面。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Backend {
    /// `niri msg agent`：AI 直接用命令行，不登记工具。
    Shorinniri {
        /// 正在运行的合成器的版本，它自己报的原话。
        compositor: String,
    },
    /// Cua Driver：登记工具 `computer`。
    Cua,
}

impl Backend {
    /// 看现在的环境：有 `NIRI_SOCKET`，并且正在运行的合成器说自己是 shorinniri。问不出来的（没有这个程序、超时、命令失败、答的不是
    /// 该有的样子）当成不是。
    #[must_use]
    pub fn detect() -> Backend {
        let in_niri = std::env::var_os("NIRI_SOCKET").is_some_and(|socket| !socket.is_empty());
        if !in_niri {
            return Backend::Cua;
        }
        let mut probe = Command::new("niri");
        probe.args(["msg", "-j", "version"]);
        match run_within(&mut probe, PROBE) {
            Ok((status, said)) if status.success() => Backend::read(&said),
            _ => Backend::Cua,
        }
    }

    /// 从 `niri msg -j version` 的回答里认。只看 `compositor`，不看 `cli`：装了新的、还没有重新登录的时候，命令行程序已经是 shorinniri，
    /// 正在运行的还是原来那一个。
    fn read(said: &str) -> Backend {
        let version: Value = serde_json::from_str(said).unwrap_or_default();
        match version["compositor"].as_str() {
            Some(compositor) if compositor.contains(MARK) => Backend::Shorinniri {
                compositor: compositor.to_string(),
            },
            _ => Backend::Cua,
        }
    }
}
