//! `computer` 怎么回答、参数怎么改、结果怎么交。

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use crate::harness::{Bench, failed, fine, unhurried};

/// 真的 Cua 有、不开放的几件。
pub const CLOSED: [&str; 7] = [
    "check_for_update",
    "install_extension",
    "set_config",
    "start_recording",
    "stop_recording",
    "get_recording_state",
    "set_agent_cursor_theme",
];

#[test]
fn one_tool_is_registered_for_local_sessions() {
    let bench = Bench::new("one_tool", "", unhurried());
    let tools = bench.core.tools();
    assert_eq!(tools.len(), 1);
    let tool = &tools[0];
    assert_eq!(tool["name"], "computer");
    assert_eq!(tool["access"], "execute");
    assert_eq!(tool["venues"], json!(["local"]));
    let schema = &tool["input_schema"];
    assert_eq!(schema["required"], json!(["tool"]));
    let args = &schema["properties"]["args"];
    assert_eq!(args["type"], "object");
    assert_eq!(args["additionalProperties"], true, "参数格式是开放的");
    assert!(!schema.to_string().contains("enum"), "{schema}");
}

#[test]
fn the_guide_is_answered_without_starting_cua() {
    let bench = Bench::new("guide", "", unhurried());
    let guide = fine(&bench.core.call_tool("computer", json!({"tool": "guide"})));
    let common = include_str!("../../src/guide/common.md").trim();
    let system = if cfg!(windows) {
        include_str!("../../src/guide/windows.md")
    } else if cfg!(target_os = "macos") {
        include_str!("../../src/guide/macos.md")
    } else {
        include_str!("../../src/guide/linux.md")
    };
    assert!(guide.starts_with(common));
    assert!(guide.ends_with(system.trim()));
    assert_eq!(bench.log.count("start"), 0, "只看说明不用启动 Cua");
}

#[test]
fn list_names_the_open_tools_with_one_sentence() {
    let bench = Bench::new("list", "", unhurried());
    let list = fine(&bench.call("list", &json!({})));
    assert!(list.contains("act: Act on a window.\n"), "{list}");
    assert!(!list.contains("second sentence"), "{list}");
    for name in CLOSED {
        assert!(!list.contains(name), "{name} 不该出现：{list}");
    }
    assert_eq!(fine(&bench.call("list", &json!({}))), list);
    assert_eq!(bench.log.received("tools/list").len(), 1, "工具表只要一次");
}

#[test]
fn describe_gives_the_whole_text_and_the_arguments() {
    let bench = Bench::new("describe", "", unhurried());
    let told = fine(&bench.call("describe", &json!({"name": "act"})));
    assert!(told.contains("The second sentence says more."), "{told}");
    assert!(told.contains("include_screenshot"), "{told}");
    assert!(
        !told.contains("session"),
        "会话由扩展填，不用告诉 AI：{told}"
    );
    let closed = failed(&bench.call("describe", &json!({"name": "set_config"})));
    assert!(closed.contains("not available"), "{closed}");
    let unknown = failed(&bench.call("describe", &json!({"name": "teleport"})));
    assert!(
        unknown.contains("teleport") && unknown.contains("list"),
        "{unknown}"
    );
    assert!(failed(&bench.call("describe", &json!({}))).contains("name"));
}

#[test]
fn every_session_gets_its_own_label() {
    let bench = Bench::new("sessions", "", unhurried());
    fine(&bench.call("act", &json!({"pid": 7, "session": "somebody-else"})));
    assert_eq!(
        bench.log.arguments("act"),
        json!({"pid": 7, "session": "miyu-s1"}),
        "AI 写的会话名不算数"
    );
    fine(&bench.call_from("s2", "c1", "act", &json!({"pid": 7})));
    assert_eq!(bench.log.arguments("act")["session"], "miyu-s2");
    // 参数格式里没有 session 的不能加：Cua 会当成不认识的参数拒绝。
    fine(&bench.call("echo", &json!({"text": "你好 😀"})));
    assert_eq!(bench.log.arguments("echo"), json!({"text": "你好 😀"}));
}

#[test]
fn windows_are_read_without_a_picture_by_default() {
    let bench = Bench::new("screenshot", "", unhurried());
    fine(&bench.call("get_window_state", &json!({"pid": 7})));
    let sent = bench.log.arguments("get_window_state");
    assert_eq!(sent["include_screenshot"], false);
    fine(&bench.call(
        "get_window_state",
        &json!({"pid": 7, "include_screenshot": true}),
    ));
    let sent = bench.log.arguments("get_window_state");
    assert_eq!(sent["include_screenshot"], true);
    // 只有读窗口这一件补，别的不补。
    fine(&bench.call("act", &json!({"pid": 7})));
    assert_eq!(bench.log.arguments("act").get("include_screenshot"), None);
}

#[test]
fn arguments_written_as_text_are_read() {
    let bench = Bench::new("text_args", "", unhurried());
    fine(&bench.call(
        "act",
        &json!("{\"pid\": 7, \"text\": \"引号 \\\" 和中文\"}"),
    ));
    let sent = bench.log.arguments("act");
    assert_eq!(sent["pid"], 7);
    assert_eq!(sent["text"], "引号 \" 和中文");
    let why = failed(&bench.call("act", &json!("pid=7")));
    assert!(why.contains("JSON object"), "{why}");
    assert_eq!(bench.log.received("tools/call").len(), 1, "写坏了的不发");
}

#[test]
fn a_missing_or_unknown_tool_is_explained() {
    let bench = Bench::new("unknown", "", unhurried());
    let why = failed(&bench.core.call_tool("computer", json!({})));
    assert!(why.contains("guide"), "{why}");
    let why = failed(&bench.call("teleport", &json!({})));
    assert!(why.contains("no tool teleport"), "{why}");
    assert!(bench.log.received("tools/call").is_empty());
}

#[test]
fn closed_tools_say_why_and_never_reach_cua() {
    let bench = Bench::new("closed", "", unhurried());
    for name in CLOSED {
        let why = failed(&bench.call(name, &json!({})));
        assert!(
            why.starts_with(&format!("{name} is not available: ")),
            "{why}"
        );
    }
    assert_eq!(bench.log.count("start"), 0);
}

#[test]
fn long_text_is_cut_and_says_how_much_is_missing() {
    let bench = Bench::new("long", "", unhurried());
    let text = fine(&bench.call("long", &json!({})));
    let kept = text.chars().filter(|c| *c == '长').count();
    assert_eq!(kept, 30_000);
    assert!(
        text.contains("10000 of 40000 characters left out"),
        "{}",
        &text[text.len() - 200..]
    );
}

#[test]
fn data_is_handed_over_unless_the_text_already_has_it() {
    let bench = Bench::new("content", "", unhurried());
    let echoed = fine(&bench.call("echo", &json!({"text": "x"})));
    assert_eq!(
        echoed, "{\"text\":\"x\"}\n{\"secret\":\"only in structuredContent\"}",
        "文字原样，后面附上数据"
    );
    let window = fine(&bench.call("get_window_state", &json!({"pid": 7})));
    assert!(window.contains("\"pid\":7"), "{window}");
    assert!(
        !window.contains("secret"),
        "控件列表文字里已经有了：{window}"
    );
    let odd = fine(&bench.call("odd", &json!({})));
    assert!(
        odd.contains("inside a resource") && odd.contains("type audio"),
        "{odd}"
    );
    assert!(!fine(&bench.call("empty", &json!({}))).is_empty());
}

#[test]
fn errors_come_back_as_failures() {
    let bench = Bench::new("errors", "", unhurried());
    let why = failed(&bench.call("fail", &json!({})));
    assert!(
        why.starts_with("background_unavailable: nothing was sent"),
        "{why}"
    );
    assert!(why.contains("picture"), "图片交不了，要说一声：{why}");
    let why = failed(&bench.call("refuse", &json!({})));
    assert_eq!(why, "pid is required");
}

/// 演核心存图片：记下每一次的参数，交回一个固定的 blob。
pub fn store(bench: &Bench) -> Arc<Mutex<Vec<(String, Value)>>> {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let stored = json!({"blob": "sha256:abc", "kind": "image", "media_type": "image/png",
                        "name": "screenshot.png", "width": 800, "height": 600});
    for (method, answer) in [
        ("blob.put", stored.clone()),
        ("blob.open", json!({"upload": "u1"})),
        ("blob.write", json!({"received": 0})),
        ("blob.close", stored),
    ] {
        let calls = Arc::clone(&calls);
        bench.core.answer(method, move |params| {
            let mut calls = calls.lock().expect("没有恐慌过");
            calls.push((method.to_string(), params.clone()));
            Ok(answer.clone())
        });
    }
    calls
}

#[test]
fn a_picture_becomes_a_blob_next_to_the_text() {
    let bench = Bench::new("picture", "", unhurried());
    let calls = store(&bench);
    let reply = bench.call("shot", &json!({}));
    assert_eq!(fine(&reply), "[1] Button \"Save\"");
    assert_eq!(
        reply["blocks"][1],
        json!({"type": "image", "blob": "sha256:abc", "media_type": "image/png",
               "width": 800, "height": 600})
    );
    assert!(!reply.to_string().contains("iVBOR"), "原文不能留在结果里");
    let calls = calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(
        calls[0],
        (
            "blob.put".to_string(),
            json!({"name": "screenshot.png", "data": "iVBORw0KGgo="})
        )
    );
}

#[test]
fn a_big_picture_goes_over_in_pieces() {
    let bench = Bench::new("pieces", "", unhurried());
    let calls = store(&bench);
    // 1,500,001 个字节：base64 是 2,000,004 个字符，末尾两个 `=`。一行放不下。
    let data = format!("{}QQ==", "QUJD".repeat(500_000));
    let reply = bench.call("shot", &json!({"data": data}));
    assert_eq!(reply["blocks"][1]["blob"], "sha256:abc");
    let calls = calls.lock().unwrap();
    let names: Vec<&str> = calls.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "blob.open",
            "blob.write",
            "blob.write",
            "blob.write",
            "blob.close"
        ]
    );
    assert_eq!(calls[0].1["size"], 1_500_001);
    let mut offset = 0;
    let mut whole = String::new();
    for (_, params) in &calls[1..4] {
        assert_eq!(params["offset"], offset);
        let piece = params["data"].as_str().unwrap();
        assert!(piece.len() / 4 * 3 <= 512 * 1024, "核心一块最多收 512 KiB");
        offset += piece.len() / 4 * 3;
        whole.push_str(piece);
    }
    assert_eq!(whole, data);
    assert!(
        bench
            .core
            .received()
            .iter()
            .all(|line| line.to_string().len() < 1024 * 1024),
        "和核心之间一行最长 1 MiB"
    );
}

#[test]
fn a_picture_that_cannot_be_stored_leaves_the_rest() {
    let bench = Bench::new("no_store", "", unhurried());
    bench.core.answer("blob.put", |_| {
        Err(json!({"code": -32010, "message": "too big", "data": {"reason": "attachment_too_big"}}))
    });
    let text = fine(&bench.call("shot", &json!({})));
    assert!(
        text.contains("Save") && text.contains("attachment_too_big"),
        "{text}"
    );
}

#[test]
fn everything_else_cua_writes_is_taken_in() {
    let bench = Bench::new("noisy", "", unhurried());
    let text = fine(&bench.call("noisy", &json!({})));
    assert_eq!(text, "heard through the noise");
    let answer_to = |id: &str| {
        bench.log.events().into_iter().find_map(|one| {
            (one["message"]["id"] == id && one["message"].get("method").is_none())
                .then(|| one["message"].clone())
        })
    };
    bench.log.wait("它的两个请求都有回答", |_| {
        answer_to("p1").is_some() && answer_to("p2").is_some()
    });
    assert_eq!(answer_to("p1").unwrap()["result"], json!({}));
    assert_eq!(answer_to("p2").unwrap()["error"]["code"], -32601);
    // 它写了一百多万字节的标准错误，没有卡住，后面照样能用。
    fine(&bench.call("echo", &json!({})));
}
