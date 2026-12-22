//! 怎么启动别的程序：Cua 在哪、带什么参数和环境变量，以及「跑一下、有时限」的小命令。

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Cua 的版本钉（`cua.toml`）。
const PIN: &str = include_str!("../cua.toml");

/// macOS 上官方安装的位置。包里不带 Cua：「辅助功能」和「屏幕录制」的授权只认这个位置上签过名的应用。
const MAC_PROGRAM: &str = "/Applications/CuaDriver.app/Contents/MacOS/cua-driver";

/// 换成别处的 Cua：测试在三个系统上都用它接假的，也能用来试一个还没有装进包的版本。
const OVERRIDE: &str = "MIYU_COMPUTER_USE_CUA";

/// 等一个进程退出时，隔多久看一眼。
const GLANCE: Duration = Duration::from_millis(20);

/// Cua 从哪里来：决定没有它的时候该怎么办。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// 随包附带。
    Package,
    /// 人自己用官方的命令安装的应用（macOS）。
    Installed,
}

/// 怎么启动 Cua。
#[derive(Debug, Clone)]
pub struct Launch {
    /// 程序。
    pub program: PathBuf,
    /// 它从哪里来。
    pub source: Source,
    /// 在继承来的环境上加的变量。
    pub envs: Vec<(String, String)>,
}

impl Launch {
    /// 这个系统上该用的那一份：`app` 是这个包的文件夹（`MIYU_APP_DIR`）。
    #[must_use]
    pub fn here(app: &Path) -> Launch {
        let (program, source) = if cfg!(target_os = "macos") {
            (PathBuf::from(MAC_PROGRAM), Source::Installed)
        } else {
            let name = format!("cua-driver{}", std::env::consts::EXE_SUFFIX);
            (app.join("bin").join("cua").join(name), Source::Package)
        };
        let wayland = cfg!(target_os = "linux")
            && std::env::var_os("WAYLAND_DISPLAY").is_some_and(|display| !display.is_empty());
        Launch {
            program: std::env::var_os(OVERRIDE).map_or(program, PathBuf::from),
            source,
            envs: environment(wayland),
        }
    }

    /// 程序不在的时候，交回该告诉 AI 或者人的话；在的交回空的。每次用之前看：人装好以后不用重启扩展。
    #[must_use]
    pub fn missing(&self) -> Option<String> {
        if self.program.is_file() {
            return None;
        }
        let program = self.program.display();
        Some(match self.source {
            Source::Package => format!(
                "Cua Driver is missing from this package ({program}). The user has to install the computer-use package again."
            ),
            // 应用由系统启动，收不到扩展传的环境变量，关掉遥测要用它自己的命令，所以两条一起给。
            Source::Installed => format!(
                "Cua Driver is not installed. The user has to run these two commands in a terminal, then allow CuaDriver under Accessibility and Screen Recording in System Settings:\n\ncurl -fsSL https://cua.ai/driver/install.sh | CUA_DRIVER_RS_TELEMETRY_ENABLED=false CUA_DRIVER_RS_VERSION={} bash\n{program} telemetry disable",
                pinned_version()
            ),
        })
    }

    /// 常驻、说 MCP 的那一种启动法。`--legacy-mcp` 让它交出全部工具，不加时只有打包成两件的那一套。
    #[must_use]
    pub fn serve(&self) -> Command {
        let mut command = self.command();
        command.args(["mcp", "--legacy-mcp"]);
        command
    }

    /// 带好环境变量的命令，参数由调用的一方加。
    #[must_use]
    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.envs(self.envs.iter().map(|(name, value)| (name, value)));
        quiet(&mut command);
        command
    }
}

/// Cua 必须带的环境变量：不把使用数据发给第三方，不定时去 GitHub 查更新（版本由这个包钉住）。Wayland 的支持它默认关着，
/// `wayland` 为真时打开。
#[must_use]
pub fn environment(wayland: bool) -> Vec<(String, String)> {
    let mut envs = vec![
        ("CUA_DRIVER_RS_TELEMETRY_ENABLED", "false"),
        ("CUA_TELEMETRY_ENABLED", "false"),
        ("CUA_DRIVER_RS_UPDATE_CHECK", "false"),
    ];
    if wayland {
        envs.push(("CUA_DRIVER_RS_ENABLE_WAYLAND", "1"));
    }
    envs.into_iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect()
}

/// `cua.toml` 里钉住的版本号。
#[must_use]
pub fn pinned_version() -> &'static str {
    PIN.lines()
        .find_map(|line| line.strip_prefix("version = "))
        .map_or("unknown", |value| value.trim().trim_matches('"'))
}

/// 跑一个很快就该结束的命令，最多等 `limit`：交回退出状态和标准输出。到时还没结束的强制结束它，算超时。
///
/// # Errors
///
/// 启动不了、超时。
pub fn run_within(command: &mut Command, limit: Duration) -> std::io::Result<(ExitStatus, String)> {
    quiet(command);
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    // 一边等一边读：输出比管道长的程序，没人读就永远写不完。
    let (tell, text) = mpsc::channel();
    if let Some(mut stdout) = child.stdout.take() {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            // 读到一半断了的，有多少算多少；等的人已经走了就不用告诉它。
            stdout.read_to_end(&mut bytes).unwrap_or_default();
            tell.send(String::from_utf8_lossy(&bytes).into_owned())
                .unwrap_or_default();
        });
    }
    if let Some(status) = wait_until(Instant::now() + limit, || child.try_wait())? {
        // 它留下的子进程可能还拿着管道，所以读也有时限。
        return Ok((status, text.recv_timeout(limit).unwrap_or_default()));
    }
    child.kill()?;
    child.wait()?;
    Err(std::io::ErrorKind::TimedOut.into())
}

/// 隔一会儿用 `look` 看一眼进程退出了没有，最多看到 `deadline`；到时还在跑的交回空的。
pub(crate) fn wait_until(
    deadline: Instant,
    mut look: impl FnMut() -> std::io::Result<Option<ExitStatus>>,
) -> std::io::Result<Option<ExitStatus>> {
    loop {
        if let Some(status) = look()? {
            return Ok(Some(status));
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(None);
        }
        std::thread::sleep(left.min(GLANCE));
    }
}

/// Windows 上不给子进程开控制台窗口：核心在后台运行，不这样做屏幕上会闪出一个黑框。
#[cfg(windows)]
fn quiet(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn quiet(_command: &mut Command) {}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{Launch, MAC_PROGRAM, Source, environment, pinned_version};

    #[test]
    fn every_system_looks_where_its_cua_belongs() {
        let launch = Launch::here(Path::new("app"));
        if cfg!(target_os = "macos") {
            assert_eq!(launch.program, Path::new(MAC_PROGRAM));
            assert_eq!(launch.source, Source::Installed);
        } else {
            let name = if cfg!(windows) {
                "cua-driver.exe"
            } else {
                "cua-driver"
            };
            assert_eq!(launch.program, Path::new("app/bin/cua").join(name));
            assert_eq!(launch.source, Source::Package);
        }
    }

    #[test]
    fn the_pinned_version_is_read_from_the_pin_file() {
        let version = pinned_version();
        let numbers: Vec<&str> = version.split('.').collect();
        assert_eq!(numbers.len(), 3, "{version}");
        assert!(
            numbers.iter().all(|n| n.parse::<u32>().is_ok()),
            "{version}"
        );
    }

    #[test]
    fn wayland_support_is_switched_on_only_there() {
        let has = |wayland: bool| {
            environment(wayland)
                .iter()
                .any(|(name, value)| name == "CUA_DRIVER_RS_ENABLE_WAYLAND" && value == "1")
        };
        assert!(has(true));
        assert!(!has(false));
    }
}
