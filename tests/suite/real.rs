//! 接真的 Cua，操作一个真的窗口。平时不跑：它要一个独立的 X 显示，里面开着 Mousepad，内容是 `first line`。
//!
//! 只能在隔离的环境里跑，不能对着人正在用的桌面。Cua 在 X11 上读不到控件时，会经 `/dev/uinput` 建内核级的虚拟键盘和指针来打字，
//! 那种设备同一台电脑上的别的桌面也收得到，所以这里连看得到 `/dev/uinput` 都不行：
//!
//! ```text
//! bwrap --unshare-net --ro-bind / / --dev /dev --proc /proc --tmpfs /tmp --tmpfs /run/user --bind <目录> <目录> \
//!   env -i PATH=/usr/bin HOME=<目录> XDG_RUNTIME_DIR=<目录> DISPLAY=… MIYU_REAL_CUA=<cua-driver> MIYU_REAL_OUT=<目录> \
//!   dbus-run-session -- <测试程序> --ignored --nocapture real::
//! ```

use std::path::{Path, PathBuf};
use std::time::Instant;

use miyu_computer_use::launch::{Launch, Source, environment};
use serde_json::{Value, json};

use crate::harness::{Bench, Log, failed, fine, unhurried};
use crate::tool::{CLOSED, store};

/// 环境里的一个路径，没有的说清楚要什么。
fn path(name: &str) -> PathBuf {
    let value = std::env::var_os(name);
    value.map_or_else(|| panic!("要设 {name}，见这个文件开头"), PathBuf::from)
}

/// `window_id=4194306 pid=16 …` 里的一个数。
fn number(text: &str, name: &str) -> u64 {
    text.split_whitespace()
        .find_map(|word| word.strip_prefix(name)?.strip_prefix('='))
        .and_then(|value| value.parse().ok())
        .unwrap_or_else(|| panic!("没有 {name}：{text}"))
}

/// 调用一次，印出用了多久、回了多少字。
fn timed(bench: &Bench, tool: &str, args: &Value) -> String {
    let start = Instant::now();
    let text = fine(&bench.call(tool, args));
    println!(
        "{tool}: {:?}，{} 个字符",
        start.elapsed(),
        text.chars().count()
    );
    text
}

#[test]
#[ignore = "要真的 Cua 和一个隔离的 X 显示"]
fn a_real_window_is_read_typed_into_and_seen() {
    let program = path("MIYU_REAL_CUA");
    let out = path("MIYU_REAL_OUT");
    for desktop in ["WAYLAND_DISPLAY", "NIRI_SOCKET"] {
        assert!(
            std::env::var_os(desktop).is_none(),
            "这是人在用的桌面：{desktop}"
        );
    }
    assert!(
        !Path::new("/dev/uinput").exists(),
        "看得到 /dev/uinput，不隔离"
    );
    let launch = Launch {
        program,
        source: Source::Package,
        envs: environment(false),
    };
    let bench = Bench::with(launch, Log(out.join("unused")), unhurried());
    let stored = store(&bench);

    let list = timed(&bench, "list", &json!({}));
    println!("{list}");
    let specs = bench.driver.specs(&|| false).expect("列得出");
    for name in CLOSED {
        assert!(
            specs.iter().any(|spec| spec.name == name),
            "Cua 改了名字，不开放的那张表要跟着改：{name}"
        );
        assert!(!list.contains(&format!("{name}:")), "{name}");
    }
    let click = timed(&bench, "describe", &json!({"name": "click"}));
    assert!(click.contains("element_token") && !click.contains("\"session\""));

    let windows = timed(&bench, "list_windows", &json!({"app": "mousepad"}));
    let (pid, window) = (number(&windows, "pid"), number(&windows, "window_id"));
    let target = json!({"pid": pid, "window_id": window});
    let before = bench.call("get_window_state", &target);
    let rows = fine(&before);
    println!("{rows}");
    assert!(rows.contains("first line"), "{rows}");
    assert_eq!(
        before["blocks"].as_array().map(Vec::len),
        Some(1),
        "没有截图"
    );

    let text = "你好，世界 😀";
    let mut typing = target.clone();
    typing["text"] = text.into();
    println!("{}", timed(&bench, "type_text", &typing));
    let rows = timed(&bench, "get_window_state", &target);
    assert!(rows.contains(text), "读回来的不对：{rows}");

    // 整段替换，写成一段文字的参数也认；不认识的会话读不到这一份快照。
    let mut steps = target.clone();
    steps["observe"] = json!({});
    steps["steps"] =
        json!([{"set_value": {"role": "text", "value": "第二段：引号 \" 和反斜杠 \\"}}]);
    println!("{}", timed(&bench, "run_steps", &json!(steps.to_string())));
    let rows = timed(&bench, "get_window_state", &target);
    assert!(rows.contains("第二段：引号 \" 和反斜杠 \\"), "{rows}");
    assert!(!rows.contains(text), "{rows}");
    let sessions = timed(&bench, "list_sessions", &json!({}));
    println!("{sessions}");

    let mut seeing = target.clone();
    seeing["include_screenshot"] = true.into();
    let seen = bench.call("get_window_state", &seeing);
    let blocks = seen["blocks"].as_array().expect("有内容");
    let images = blocks.iter().filter(|block| block["type"] == "image");
    assert_eq!(images.count(), 1, "{seen}");
    let picture = stored.lock().expect("没有恐慌过");
    let data = picture[0].1["data"].as_str().expect("小图一次交完");
    std::fs::write(out.join("screenshot.b64"), data).expect("写得进");

    let why = failed(&bench.call("click", &json!({"pid": pid, "bogus": 1})));
    println!("{why}");
    assert!(why.contains("bogus"));
}
