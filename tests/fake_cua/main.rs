//! 测试用的假 Cua：说同样的 MCP，每件工具专门演一种情况。写成 Rust 程序，三个系统上都能跑。
//!
//! 收到的每条消息、启动、退出都一行一条记进 `FAKE_CUA_LOG` 指的文件，测试看它判断真的发生了什么。`FAKE_CUA_MODE` 换一种不正常的
//! 启动或退出。它还能演 `niri msg -j version`（`FAKE_NIRI`）。

use std::fs::OpenOptions;
use std::io::{BufRead, Write};
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;

use serde_json::{Value, json};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["mcp", "--legacy-mcp"] => serve(),
        ["--version"] => {
            println!("cua-driver 9.9.9");
            ExitCode::SUCCESS
        }
        ["msg", "-j", "version"] => niri(),
        ["hold"] => {
            sleep(8000);
            ExitCode::SUCCESS
        }
        _ => ExitCode::from(2),
    }
}

/// `FAKE_NIRI` 是 `hang` 时一直不回答，是 `fail` 时说对了话、但是退出码不是 0，别的原样印出来。
fn niri() -> ExitCode {
    log(&json!({"event": "niri"}));
    match std::env::var("FAKE_NIRI").unwrap_or_default().as_str() {
        "hang" => {
            sleep(30_000);
            ExitCode::SUCCESS
        }
        "fail" => {
            println!(r#"{{"cli":"26.04-shorin","compositor":"26.04-shorin"}}"#);
            ExitCode::FAILURE
        }
        said => {
            println!("{said}");
            ExitCode::SUCCESS
        }
    }
}

fn serve() -> ExitCode {
    let seen: serde_json::Map<String, Value> = std::env::vars()
        .filter(|(name, _)| name.contains("CUA"))
        .map(|(name, value)| (name, value.into()))
        .collect();
    log(&json!({"event": "start", "env": seen}));
    let mode = std::env::var("FAKE_CUA_MODE").unwrap_or_default();
    if mode == "broken" {
        eprintln!("\u{1b}[31merror\u{1b}[0m while loading shared libraries: libXtst.so.6");
        return ExitCode::from(127);
    }
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let message: Value = serde_json::from_str(&line).expect("扩展写的每一行都是 JSON");
        log(&json!({"event": "message", "message": message}));
        if mode == "mute" {
            continue;
        }
        let id = message["id"].clone();
        match message["method"].as_str() {
            Some("initialize") => answer(
                &id,
                &json!({"protocolVersion": "2025-06-18", "capabilities": {"tools": {}},
                        "serverInfo": {"name": "fake-cua", "version": "9.9.9"}}),
            ),
            Some("tools/list") => answer(&id, &json!({"tools": tools()})),
            Some("tools/call") => {
                let params = message["params"].clone();
                // 每个调用一个线程：慢的那个没做完时，后面的照样收得到。
                std::thread::spawn(move || act(&id, &params));
            }
            _ => {}
        }
    }
    log(&json!({"event": "eof"}));
    if mode == "stubborn" {
        loop {
            log(&json!({"event": "still here"}));
            sleep(20);
        }
    }
    ExitCode::SUCCESS
}

/// 工具表。`echo` 没有 `session` 这一格，`act` 和 `get_window_state` 有。
fn tools() -> Vec<Value> {
    let with_session = json!({"type": "object", "required": ["pid", "session"], "properties": {
        "pid": {"type": "integer"},
        "session": {"type": "string", "description": "a label"},
        "include_screenshot": {"type": "boolean"},
    }});
    let open = json!({"type": "object", "properties": {"text": {"type": "string"}}});
    let mut tools = vec![
        json!({"name": "act", "inputSchema": with_session,
               "description": "Act on a window. The second sentence says more."}),
        json!({"name": "get_window_state", "inputSchema": with_session,
               "description": "Read a window."}),
    ];
    for name in [
        "echo",
        "long",
        "fail",
        "refuse",
        "shot",
        "odd",
        "empty",
        "slow",
        "crash",
        "noisy",
        // 真的 Cua 也有、扩展不开放的几件。
        "check_for_update",
        "install_extension",
        "set_config",
        "start_recording",
        "stop_recording",
        "get_recording_state",
        "set_agent_cursor_theme",
    ] {
        tools.push(json!({"name": name, "inputSchema": open,
                          "description": format!("The {name} case. More words.")}));
    }
    tools
}

fn act(id: &Value, params: &Value) {
    let args = &params["arguments"];
    match params["name"].as_str().unwrap_or_default() {
        // 把收到的参数原样说回来。
        "echo" | "act" | "get_window_state" => {
            answer(
                id,
                &json!({"content": [text(&args.to_string())],
                               "structuredContent": {"secret": "only in structuredContent"}}),
            );
        }
        "long" => answer(id, &json!({"content": [text(&"长".repeat(40_000))]})),
        "fail" => answer(
            id,
            &json!({"isError": true, "content": [
                text("background_unavailable: nothing was sent"),
                {"type": "image", "mimeType": "image/png", "data": "AAAA"},
            ]}),
        ),
        "refuse" => say(&json!({"jsonrpc": "2.0", "id": id,
                                "error": {"code": -32602, "message": "pid is required"}})),
        "shot" => {
            let data = args["data"].as_str().unwrap_or("iVBORw0KGgo=");
            answer(
                id,
                &json!({"content": [
                    text("[1] Button \"Save\""),
                    {"type": "image", "mimeType": "image/png", "data": data},
                ]}),
            );
        }
        "odd" => answer(
            id,
            &json!({"content": [
                {"type": "resource", "resource": {"uri": "skill://x", "text": "inside a resource"}},
                {"type": "audio", "mimeType": "audio/wav", "data": "AAAA"},
            ]}),
        ),
        "empty" => answer(id, &json!({"content": []})),
        "slow" => {
            log(&json!({"event": "begin", "say": args["say"]}));
            sleep(args["ms"].as_u64().unwrap_or(500));
            log(&json!({"event": "end", "say": args["say"]}));
            answer(
                id,
                &json!({"content": [text(args["say"].as_str().unwrap_or_default())]}),
            );
        }
        "crash" => {
            eprintln!("fake-cua: the display went away");
            if args["leave_child"] == true {
                leave_child();
            }
            std::process::exit(3);
        }
        // 标准错误写得比管道能装的多，标准输出上夹着看不懂的行、通知、它自己的请求。
        "noisy" => {
            for _ in 0..4000 {
                eprintln!("{}", "noise ".repeat(50));
            }
            let mut out = std::io::stdout().lock();
            out.write_all(b"not json \xff\xfe\n\n").expect("写得出");
            drop(out);
            say(
                &json!({"jsonrpc": "2.0", "method": "notifications/message", "params": {"data": "hi"}}),
            );
            say(&json!({"jsonrpc": "2.0", "id": "p1", "method": "ping"}));
            say(
                &json!({"jsonrpc": "2.0", "id": "p2", "method": "sampling/createMessage", "params": {}}),
            );
            say(
                &json!({"jsonrpc": "2.0", "id": 999_999, "result": {"content": [text("nobody asked")]}}),
            );
            answer(id, &json!({"content": [text("heard through the noise")]}));
        }
        other => say(&json!({"jsonrpc": "2.0", "id": id,
                             "error": {"code": -32601, "message": format!("no tool {other}")}})),
    }
}

/// 像它打开的应用那样活得比它久，还拿着它的标准输出。
#[expect(clippy::zombie_processes, reason = "演的就是不等它退出")]
fn leave_child() {
    let program = std::env::current_exe().expect("知道自己在哪");
    Command::new(program)
        .arg("hold")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("启动得了");
}

fn text(text: &str) -> Value {
    json!({"type": "text", "text": text})
}

fn answer(id: &Value, result: &Value) {
    say(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
}

/// 写一行。对方已经不读了就算了：它要退出了。
fn say(message: &Value) {
    let mut out = std::io::stdout().lock();
    if writeln!(out, "{message}")
        .and_then(|()| out.flush())
        .is_err()
    {
        std::process::exit(0);
    }
}

fn log(event: &Value) {
    let Some(path) = std::env::var_os("FAKE_CUA_LOG") else {
        return;
    };
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .expect("记录打得开");
    // 一次写完一整行，两个线程同时记也不会混在一起。
    file.write_all(format!("{event}\n").as_bytes())
        .expect("记录写得进");
}

fn sleep(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}
