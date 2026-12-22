//! 真的启动 `miyu-computer-use`：环境变量、判断 niri、退出时不留下 Cua、给人看的命令。

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::harness::{FAKE, Log, fine, scratch};

const PROGRAM: &str = env!("CARGO_BIN_EXE_miyu-computer-use");

/// 一个装好的包：假 Cua 放在真的该放的位置。用硬链接，不拷贝：别的测试正在启动进程时，刚写完的程序会因为「正在被写」启动不了。
struct Installed {
    dir: PathBuf,
    log: Log,
}

impl Installed {
    fn new(name: &str) -> Installed {
        let dir = scratch(name);
        let installed = Installed {
            log: Log(dir.join("log")),
            dir,
        };
        let niri = format!("niri{}", std::env::consts::EXE_SUFFIX);
        for program in [installed.cua(), installed.dir.join("path").join(niri)] {
            let folder = program.parent().expect("有上一级");
            std::fs::create_dir_all(folder).expect("建得了");
            std::fs::hard_link(FAKE, &program).expect("链得上");
        }
        installed
    }

    /// 环境里和桌面有关的先去掉：跑测试的机器自己可能就在 niri 里。
    fn command(&self) -> Command {
        let mut command = Command::new(PROGRAM);
        command
            .env("MIYU_APP_DIR", self.dir.join("app"))
            .env("FAKE_CUA_LOG", &self.log.0)
            .env("PATH", self.dir.join("path"))
            .env_remove("FAKE_CUA_MODE")
            .env_remove("NIRI_SOCKET")
            .env_remove("WAYLAND_DISPLAY");
        // macOS 上该找的是 /Applications 里的应用，测试不能往那里放东西，指过来。别的系统上不指，连同位置一起测。
        if cfg!(target_os = "macos") {
            command.env("MIYU_COMPUTER_USE_CUA", self.cua());
        }
        command
    }

    /// 假 Cua 放在包里的哪里。
    fn cua(&self) -> PathBuf {
        let name = format!("cua-driver{}", std::env::consts::EXE_SUFFIX);
        self.dir.join("app").join("bin").join("cua").join(name)
    }

    fn output(&self, args: &[&str]) -> Output {
        self.command().args(args).output().expect("启动得了")
    }
}

/// 在另一个进程里跑着的扩展，这边演核心。
struct Running {
    child: Child,
    lines: Receiver<Value>,
}

impl Running {
    /// 启动、握手，交回它登记的工具。
    fn start(command: &mut Command) -> (Running, Vec<Value>) {
        let mut child = command
            .arg("serve")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("启动得了");
        let stdout = BufReader::new(child.stdout.take().expect("接了标准输出"));
        let (tell, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in stdout.lines().map_while(Result::ok) {
                let message = serde_json::from_str(&line).expect("每一行都是 JSON");
                if tell.send(message).is_err() {
                    return;
                }
            }
        });
        let mut running = Running { child, lines };
        let hello = running.next();
        assert_eq!(hello["method"], "hello");
        running.write(&json!({"jsonrpc": "2.0", "id": hello["id"],
                              "result": {"protocol": 1, "config": {}, "language": "en"}}));
        let provide = running.next();
        assert_eq!(provide["method"], "provide");
        running.write(&json!({"jsonrpc": "2.0", "id": provide["id"], "result": {}}));
        let tools = provide["params"]["tools"].as_array().cloned();
        (running, tools.expect("有这一格"))
    }

    fn next(&self) -> Value {
        self.lines
            .recv_timeout(Duration::from_secs(10))
            .expect("十秒之内有下一条")
    }

    fn write(&mut self, message: &Value) {
        let stdin = self.child.stdin.as_mut().expect("还没关");
        writeln!(stdin, "{message}").expect("写得进");
    }

    fn computer(&mut self, tool: &str) -> Value {
        self.write(&json!({"jsonrpc": "2.0", "id": "t1", "method": "tool.call",
                           "params": {"session": "s1", "call_id": "c1", "tool": "computer",
                                      "args": {"tool": tool}, "cwd": "/", "owner": true}}));
        self.next()["result"].clone()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // 断言没过、半路停下的，也不留下进程。
        if !matches!(self.child.try_wait(), Ok(Some(_)))
            && let Err(error) = self.child.kill().and_then(|()| self.child.wait())
        {
            eprintln!("扩展没结束掉：{error}");
        }
    }
}

/// shorinniri 的回答，真的抄来的。
const SHORINNIRI: &str = r#"{"cli":"26.04-shorin (v26.04-667-g20cb4ef5)","compositor":"26.04-shorin (v26.04-666-gab6cb982)"}"#;

/// Cua 启动时看到的环境变量。
fn environment(log: &Log) -> Value {
    log.events()
        .iter()
        .find(|one| one["event"] == "start")
        .map(|one| one["env"].clone())
        .expect("启动过")
}

#[test]
fn cua_runs_without_telemetry_and_leaves_with_the_extension() {
    let installed = Installed::new("environment");
    let (mut running, tools) = Running::start(&mut installed.command());
    assert_eq!(tools.len(), 1);
    fine(&running.computer("echo"));
    let env = environment(&installed.log);
    assert_eq!(env["CUA_DRIVER_RS_TELEMETRY_ENABLED"], "false");
    assert_eq!(env["CUA_TELEMETRY_ENABLED"], "false");
    assert_eq!(env["CUA_DRIVER_RS_UPDATE_CHECK"], "false");
    assert_eq!(env.get("CUA_DRIVER_RS_ENABLE_WAYLAND"), None);
    // 核心关掉扩展的标准输入，就是请它退出。
    drop(running.child.stdin.take());
    let start = Instant::now();
    let status = running.child.wait().expect("等得到");
    assert!(status.success(), "{status}");
    assert!(start.elapsed() < Duration::from_secs(5), "核心只等 5 秒");
    assert_eq!(
        installed.log.count("eof"),
        1,
        "扩展退出之前，Cua 已经退出了"
    );
}

#[test]
fn a_cua_that_will_not_leave_is_gone_before_the_extension_is() {
    let installed = Installed::new("stubborn_exit");
    let mut command = installed.command();
    command.env("FAKE_CUA_MODE", "stubborn");
    let (mut running, _) = Running::start(&mut command);
    fine(&running.computer("echo"));
    drop(running.child.stdin.take());
    let start = Instant::now();
    assert!(running.child.wait().expect("等得到").success());
    assert!(start.elapsed() < Duration::from_secs(5), "核心只等 5 秒");
    assert!(installed.log.count("still here") > 2, "请过它，它没有走");
    installed.log.wait_gone();
}

#[test]
fn wayland_support_follows_the_desktop() {
    let installed = Installed::new("wayland");
    let mut command = installed.command();
    command.env("WAYLAND_DISPLAY", "wayland-9");
    let (mut running, _) = Running::start(&mut command);
    fine(&running.computer("echo"));
    let on = environment(&installed.log)
        .get("CUA_DRIVER_RS_ENABLE_WAYLAND")
        .cloned();
    let want = cfg!(target_os = "linux").then(|| json!("1"));
    assert_eq!(on, want);
}

#[test]
fn cua_leaves_when_the_extension_is_killed() {
    let installed = Installed::new("killed");
    let (mut running, _) = Running::start(&mut installed.command());
    fine(&running.computer("echo"));
    running.child.kill().expect("杀得掉");
    installed
        .log
        .wait("Cua 自己退出", |log| log.count("eof") == 1);
}

#[test]
fn shorinniri_needs_no_tool() {
    let installed = Installed::new("shorinniri");
    let mut command = installed.command();
    command
        .env("NIRI_SOCKET", "/run/niri")
        .env("FAKE_NIRI", SHORINNIRI);
    let (mut running, tools) = Running::start(&mut command);
    assert!(tools.is_empty(), "{tools:?}");
    // 不登记工具，也要一直连着。
    std::thread::sleep(Duration::from_millis(300));
    assert!(running.child.try_wait().expect("看得到").is_none());
}

#[test]
fn every_other_niri_gets_cua() {
    for (kind, said) in [
        (
            // 装了 shorinniri，还没有重新登录：正在运行的是官方的。
            "only_the_cli",
            r#"{"cli":"26.04-shorin (v26.04-667-g20cb4ef5)","compositor":"26.04 (8ed0da4)"}"#,
        ),
        (
            "official",
            r#"{"cli":"26.04 (8ed0da4)","compositor":"26.04 (8ed0da4)"}"#,
        ),
        ("no_compositor", r#"{"cli":"26.04-shorin"}"#),
        ("not_json", "compositor: 26.04-shorin"),
        ("fail", "fail"),
        ("hang", "hang"),
    ] {
        let installed = Installed::new(&format!("niri_{kind}"));
        let mut command = installed.command();
        command
            .env("NIRI_SOCKET", "/run/niri")
            .env("FAKE_NIRI", said);
        let start = Instant::now();
        let (_running, tools) = Running::start(&mut command);
        assert_eq!(tools.len(), 1, "{kind}");
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "{kind}：{:?}",
            start.elapsed()
        );
        assert_eq!(installed.log.count("niri"), 1, "{kind}：真的问过");
    }
}

#[test]
fn without_a_niri_socket_nobody_is_asked() {
    let installed = Installed::new("niri_absent");
    let mut command = installed.command();
    command.env("FAKE_NIRI", SHORINNIRI);
    let (_running, tools) = Running::start(&mut command);
    assert_eq!(tools.len(), 1);
    assert_eq!(installed.log.count("niri"), 0);
}

#[test]
fn people_can_see_the_state() {
    let installed = Installed::new("status");
    let told = |output: &Output| String::from_utf8_lossy(&output.stdout).into_owned();
    let output = installed.output(&[]);
    let text = told(&output);
    assert!(output.status.success());
    assert!(text.contains("backend: Cua Driver"), "{text}");
    assert!(text.contains("ready (cua-driver 9.9.9)"), "{text}");
    let pinned = include_str!("../../cua.toml")
        .lines()
        .find_map(|line| line.strip_prefix("version = "))
        .map(|version| version.trim_matches('"'))
        .expect("钉了版本");
    assert!(text.contains(&format!("Cua Driver {pinned}")), "{text}");

    let output = installed
        .command()
        .env("NIRI_SOCKET", "/run/niri")
        .env("FAKE_NIRI", SHORINNIRI)
        .output()
        .expect("启动得了");
    assert!(
        told(&output).contains("backend: shorinniri 26.04-shorin (v26.04-666-gab6cb982)"),
        "{}",
        told(&output)
    );

    std::fs::remove_file(installed.cua()).expect("删得掉");
    let text = told(&installed.output(&[]));
    let want = if cfg!(target_os = "macos") {
        "https://cua.ai/driver/install.sh"
    } else {
        "missing from this package"
    };
    assert!(text.contains(want), "{text}");

    let output = installed.output(&["--help"]);
    assert!(output.status.success() && told(&output).contains("usage:"));
    let output = installed.output(&["frobnicate"]);
    assert_eq!(output.status.code(), Some(2));
    let output = installed
        .command()
        .env_remove("MIYU_APP_DIR")
        .output()
        .expect("启动得了");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("MIYU_APP_DIR"));
}
