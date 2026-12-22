//! 工具 `computer`：`{"tool": 名字, "args": {…}}`。`guide`、`list`、`describe` 由扩展自己回答，别的名字转给 Cua。
//!
//! 只登记这一件，是因为 Cua 的全部工具说明有 205 KB，放不进上下文；某一件的参数格式由 AI 用 `describe` 按需看。

use std::sync::Arc;

use miyu_ext::{Call, Extension, Reply, Tool};
use serde_json::{Map, Value, json};

use crate::driver::{Driver, Spec};
use crate::mcp::Failure;
use crate::{content, guide};

const DESCRIPTION: &str = "Operate desktop apps on this computer: read a window's controls, click, type, press keys, take screenshots, launch apps, mostly in the background. Call it with tool \"guide\" once before anything else to learn how it works. \"list\" names every other tool, and \"describe\" with args {\"name\": \"click\"} gives one tool's arguments.";

/// 一次调用最多多久。Cua 自己的上限最长是 120 秒（`run_script`、读很大的窗口），再留出排队和启动的时间。
const TIMEOUT_MS: u64 = 180_000;

/// 不开放的 Cua 工具，和告诉 AI 的原因。
const CLOSED: [(&str, &str); 7] = [
    ("check_for_update", UPDATES),
    (
        "install_extension",
        "Cua Driver add-ons are not used here. Work with the listed tools.",
    ),
    (
        "set_config",
        "Cua Driver's settings are fixed. Pass the option on the call itself, such as max_elements or max_image_dimension.",
    ),
    ("start_recording", RECORDING),
    ("stop_recording", RECORDING),
    ("get_recording_state", RECORDING),
    (
        "set_agent_cursor_theme",
        "The look of the agent cursor is fixed.",
    ),
];
const UPDATES: &str = "Cua Driver comes with Miyu's computer-use package and is updated with it.";
const RECORDING: &str = "Recording the screen is not available here.";

/// `list` 里一件工具的说明最多多少个字符。
const SUMMARY: usize = 160;

/// 把 `computer` 登记进扩展。
pub fn register(ext: &mut Extension, driver: Arc<Driver>) {
    ext.tool(
        Tool::new("computer", DESCRIPTION)
            .schema(json!({
                "type": "object",
                "properties": {
                    "tool": {"type": "string", "description": "guide, list, describe, or the name of a tool from list."},
                    "args": {"type": "object", "description": "That tool's arguments.", "additionalProperties": true},
                },
                "required": ["tool"],
            }))
            .access("execute")
            .venues(&["local"])
            .display_name(json!({"en": "Computer use", "zh": "电脑操控"}))
            .subject("tool")
            .timeout_ms(TIMEOUT_MS),
        move |args, call| answer(&driver, args, call),
    );
}

fn answer(driver: &Driver, args: &Value, call: &Call) -> Reply {
    let tool = args["tool"].as_str().unwrap_or_default().trim();
    let args = match arguments(&args["args"]) {
        Ok(args) => args,
        Err(why) => return Reply::failed(why),
    };
    match tool {
        "" => return Reply::failed("`tool` is missing. Start with {\"tool\": \"guide\"}."),
        "guide" => return Reply::text(guide::text()),
        _ => {}
    }
    if let Some(why) = driver.missing() {
        return Reply::failed(format!(
            "{why}\n\nTell the user. Installing software is their decision: do not do it yourself."
        ));
    }
    match tool {
        "list" => list(driver, call),
        "describe" => describe(driver, &args, call),
        name => run(driver, name, args, call),
    }
}

/// `args` 的内容：对象照收，没写的当成空的。核心会把写成文字的对象还原；还原不了的到这里仍是文字，再认一次，认不出就说清楚。
fn arguments(args: &Value) -> Result<Map<String, Value>, String> {
    let wrong = || "`args` must be a JSON object, such as {\"pid\": 42}.".to_string();
    match args {
        Value::Null => Ok(Map::new()),
        Value::Object(args) => Ok(args.clone()),
        Value::String(text) if text.trim().is_empty() => Ok(Map::new()),
        Value::String(text) => {
            serde_json::from_str(text).map_err(|error| format!("{} {error}.", wrong()))
        }
        _ => Err(wrong()),
    }
}

/// 不开放的工具，交回原因。
fn closed(name: &str) -> Option<&'static str> {
    CLOSED
        .iter()
        .find(|(closed, _)| *closed == name)
        .map(|(_, why)| *why)
}

fn list(driver: &Driver, call: &Call) -> Reply {
    let specs = match driver.specs(&|| call.cancelled()) {
        Ok(specs) => specs,
        Err(failure) => return Reply::failed(explain(failure)),
    };
    let lines: Vec<String> = specs
        .iter()
        .filter(|spec| closed(&spec.name).is_none())
        .map(|spec| format!("{}: {}", spec.name, summary(&spec.description)))
        .collect();
    Reply::text(lines.join("\n"))
}

fn describe(driver: &Driver, args: &Map<String, Value>, call: &Call) -> Reply {
    let Some(name) = args.get("name").and_then(Value::as_str) else {
        return Reply::failed("Give the tool to describe: {\"name\": \"click\"}.");
    };
    match find(driver, name, call) {
        Ok(spec) => Reply::text(format!(
            "{}\n\n{}\n\nArguments (JSON Schema):\n{}",
            spec.name, spec.description, spec.schema
        )),
        Err(why) => Reply::failed(why),
    }
}

/// 找一件开放的工具；不开放的、没有的，交回告诉 AI 的原因。
fn find(driver: &Driver, name: &str, call: &Call) -> Result<Spec, String> {
    if let Some(why) = closed(name) {
        return Err(format!("{name} is not available: {why}"));
    }
    let specs = driver.specs(&|| call.cancelled()).map_err(explain)?;
    specs
        .iter()
        .find(|spec| spec.name == name)
        .cloned()
        .ok_or_else(|| format!("There is no tool {name}. {{\"tool\": \"list\"}} names every tool."))
}

fn run(driver: &Driver, name: &str, mut args: Map<String, Value>, call: &Call) -> Reply {
    let spec = match find(driver, name, call) {
        Ok(spec) => spec,
        Err(why) => return Reply::failed(why),
    };
    if spec.takes_session {
        // Cua 的窗口快照按这个名字分开：换成会话自己的，两个会话就不会用到对方的控件编号。
        args.insert(
            "session".to_string(),
            format!("miyu-{}", call.session()).into(),
        );
    }
    if name == "get_window_state" {
        rows_only(&mut args);
    }
    match driver.call(name, &args, &|| call.cancelled()) {
        Ok(result) => content::reply(call.core(), name, &result),
        Err(failure) => Reply::failed(explain(failure)),
    }
}

/// 读窗口时默认不要截图：一张截图比控件列表贵，要看样子时 AI 自己写 `include_screenshot`。
fn rows_only(args: &mut Map<String, Value>) {
    let given = |name: &str| args.get(name).is_some_and(|value| !value.is_null());
    // 不要控件列表的，就是只要截图；两样都不要 Cua 会当成错误。
    let picture_only = args.get("include_accessibility_tree") == Some(&Value::Bool(false));
    if !given("include_screenshot") && !picture_only {
        args.insert("include_screenshot".to_string(), false.into());
    }
}

/// 没有成的调用怎么告诉 AI。
fn explain(failure: Failure) -> String {
    match failure {
        Failure::Cancelled => {
            "Interrupted. The action may have been carried out in part. Read the window again before you go on: the old element tokens may be gone.".to_string()
        }
        Failure::Refused(why) => why,
        Failure::Stopped(why) => format!(
            "{why}\nThe next call starts it again. Read the window again before you go on: the action may have been carried out in part, and the old element tokens are gone."
        ),
    }
}

/// 说明的第一句，太长的截断。
fn summary(description: &str) -> String {
    let line = description.trim().lines().next().unwrap_or_default();
    // 句号后面跟着空格和大写字母（或者反引号）的才是一句的结尾，`e.g. foo` 不是。
    let end = line
        .match_indices(". ")
        .find(|(at, _)| line[at + 2..].starts_with(|next: char| next.is_uppercase() || next == '`'))
        .map_or(line.len(), |(at, _)| at + 1);
    let sentence = &line[..end];
    if sentence.chars().count() <= SUMMARY {
        return sentence.to_string();
    }
    let kept: String = sentence.chars().take(SUMMARY).collect();
    format!("{}…", kept.trim_end())
}

#[cfg(test)]
mod tests;
