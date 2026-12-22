//! 把 MCP 的结果换成交给 AI 的内容：`content` 里的文字原样、图片存成 blob。
//!
//! `structuredContent` 有两种情况。[`COMPLETE`] 里的工具，文字已经说全了，JSON 只是再说一遍（控件列表整份都在里面），只补文字没有
//! 说到的几句，见 [`footnote`]。别的工具整份附在后面：例如 `get_browser_state` 的文字只有「9 action ref(s)」这样一句，页面内容全在
//! JSON 里。默认附上，是因为少交的数据没有人看得出来，AI 只会去猜。

use miyu_ext::{Core, Reply};
use serde_json::{Map, Value, json};

use crate::blob;

/// 一次结果最多交多少个字符的文字，所有段加在一起算。
pub(crate) const TEXT_LIMIT: usize = 30_000;

/// 文字已经说全的工具：在 Cua 0.84.0 上逐个对照过 `content` 和 `structuredContent`（Windows 11 和 Linux）。换版本时重新对照。
const COMPLETE: [&str; 21] = [
    "bring_to_front",
    "browser_navigate",
    "check_permissions",
    "click",
    "double_click",
    "drag",
    "get_config",
    "get_cursor_position",
    "get_desktop_state",
    "get_guide",
    "get_screen_size",
    "get_window_state",
    "health_report",
    "hotkey",
    "launch_app",
    "list_windows",
    "press_key",
    "run_steps",
    "scroll",
    "set_value",
    "type_text",
];

/// 一次 `tools/call` 的结果换成工具的回答。`isError` 为真的作为失败交回。
pub(crate) fn reply(core: &Core, tool: &str, result: &Value) -> Reply {
    let failed = result["isError"] == true;
    let structured = &result["structuredContent"];
    let content = result["content"].as_array().map_or(&[][..], Vec::as_slice);
    let mut blocks = Vec::new();
    for item in content {
        blocks.push(match item["type"].as_str() {
            Some("text") => text(item["text"].as_str().unwrap_or_default()),
            // 失败的结果只能带文字（开发包如此），图片不必存。
            Some("image") if failed => text("[A picture came with this error and was left out.]"),
            Some("image") => picture(core, item),
            Some("resource") if item["resource"]["text"].is_string() => {
                text(item["resource"]["text"].as_str().unwrap_or_default())
            }
            kind => text(&format!(
                "[Left out: content of type {}.]",
                kind.unwrap_or("unknown")
            )),
        });
    }
    if !failed && let Some(data) = data(tool, structured) {
        blocks.push(text(&data));
    }
    shorten(&mut blocks);
    if blocks.is_empty() {
        blocks.push(text("Done. Cua Driver returned no text."));
    }
    // 截断以后才加：控件列表再长，这一句也不能丢。
    if let Some(note) = footnote(structured, &blocks) {
        blocks.push(text(&note));
    }
    if failed {
        let said: Vec<&str> = blocks
            .iter()
            .filter_map(|block| block["text"].as_str())
            .collect();
        Reply::failed(said.join("\n"))
    } else {
        Reply::blocks(blocks)
    }
}

fn text(text: &str) -> Value {
    json!({"type": "text", "text": text})
}

/// 文字没有说全的工具，要附在后面的数据。
fn data(tool: &str, structured: &Value) -> Option<String> {
    if tool == "list_apps" {
        // 整份有 25 KB。文字只列了正在运行的，按名字启动要用的是没在运行的那些名字。
        let names: Vec<&str> = structured["apps"]
            .as_array()?
            .iter()
            .filter(|app| app["running"] == false)
            .filter_map(|app| app["name"].as_str())
            .collect();
        return (!names.is_empty()).then(|| format!("Not running: {}", names.join(", ")));
    }
    let empty = structured.as_object().is_none_or(Map::is_empty);
    (!empty && !COMPLETE.contains(&tool)).then(|| structured.to_string())
}

/// Cua 只写在 `structuredContent` 里、AI 又必须知道的话：效果没有核实（文字只说 `Typed 3 character(s)`，看上去像成功了），和它给的
/// 提示（例如切到前台要先得到用户允许，文字却只说切到前台重试）、读到的内容可能过时的原因。文字里已经有的不重复。
fn footnote(structured: &Value, blocks: &[Value]) -> Option<String> {
    let unsure = match structured["effect"].as_str() {
        Some("unverifiable") => "Effect not verified.",
        Some("suspected_noop") => "This probably had no effect.",
        _ => "",
    };
    let said = |words: &str| {
        blocks
            .iter()
            .filter_map(|block| block["text"].as_str())
            .any(|text| text.contains(words))
    };
    let notes: Vec<&str> = [&structured["degraded_reason"], &structured["hint"]]
        .into_iter()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|words| !said(words))
        .collect();
    let note = [&[unsure], notes.as_slice()].concat().join(" ");
    let note = note.trim();
    (!note.is_empty()).then(|| note.to_string())
}

/// 图片存不进去时说一句，不让整个结果作废：控件列表可能还在同一份结果里。
fn picture(core: &Core, item: &Value) -> Value {
    let data = item["data"].as_str().unwrap_or_default();
    let media_type = item["mimeType"].as_str().unwrap_or("image/png");
    blob::image(core, data, media_type)
        .unwrap_or_else(|why| text(&format!("[The picture could not be stored: {why}]")))
}

/// 文字加在一起超过 [`TEXT_LIMIT`] 个字符时截断，在截断的地方写明少了多少；后面的文字段整段去掉，图片留着。
fn shorten(blocks: &mut Vec<Value>) {
    let total: usize = blocks
        .iter()
        .filter_map(|block| block["text"].as_str())
        .map(|text| text.chars().count())
        .sum();
    if total <= TEXT_LIMIT {
        return;
    }
    let mut left = TEXT_LIMIT;
    let mut cut = false;
    blocks.retain_mut(|block| {
        let Some(text) = block["text"].as_str() else {
            return true;
        };
        if cut {
            return false;
        }
        let length = text.chars().count();
        if length <= left {
            left -= length;
            return true;
        }
        cut = true;
        let kept: String = text.chars().take(left).collect();
        block["text"] = format!(
            "{kept}\n[Cut here: {} of {total} characters left out. Ask for less, for example with `query` or `max_elements`.]",
            total - TEXT_LIMIT
        )
        .into();
        true
    });
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{TEXT_LIMIT, data, footnote, shorten, text};

    #[test]
    fn data_that_the_text_leaves_out_is_handed_over() {
        let page = json!({"outline": "textbox 名字", "refs": [{"ref": "p1:0"}]});
        let given = data("get_browser_state", &page).expect("页面内容只在这里");
        assert!(given.contains("p1:0") && given.contains("textbox 名字"));
        assert!(
            data("a_tool_added_later", &page).is_some(),
            "不认识的工具也附上，不能悄悄少交"
        );
        assert_eq!(data("get_window_state", &page), None, "控件列表文字里有");
        assert_eq!(data("get_browser_state", &json!({})), None);
        assert_eq!(data("get_browser_state", &json!(null)), None);
    }

    #[test]
    fn installed_apps_are_listed_by_name_only() {
        let apps = json!({"apps": [
            {"name": "msedge.exe", "running": true, "launch_path": null},
            {"name": "计算器", "running": false, "launch_path": "shell:x"},
            {"name": "画图", "running": false},
        ]});
        assert_eq!(
            data("list_apps", &apps).as_deref(),
            Some("Not running: 计算器, 画图")
        );
        assert_eq!(data("list_apps", &json!({"apps": []})), None);
    }

    #[test]
    fn a_stale_reading_says_why() {
        let rows = [text("[0] Button")];
        let read = json!({"degraded_reason": "occluded: the tree may be stale."});
        assert_eq!(
            footnote(&read, &rows).as_deref(),
            Some("occluded: the tree may be stale.")
        );
    }

    #[test]
    fn an_unverified_effect_and_its_hint_reach_the_model() {
        let typed = [text("Typed 3 character(s) (via AT-SPI).")];
        let hint = "The text was delivered but not read back.";
        assert_eq!(
            footnote(&json!({"effect": "unverifiable", "hint": hint}), &typed).as_deref(),
            Some("Effect not verified. The text was delivered but not read back.")
        );
        assert_eq!(
            footnote(&json!({"effect": "suspected_noop"}), &typed).as_deref(),
            Some("This probably had no effect.")
        );
        assert_eq!(
            footnote(&json!({"effect": "refused", "hint": hint}), &typed).as_deref(),
            Some(hint),
            "被拒绝的，文字里已经说了，只补提示"
        );
    }

    #[test]
    fn nothing_is_added_when_the_text_already_says_it() {
        let blocks = [text("Clicked. Read the window again.")];
        assert_eq!(footnote(&json!({"effect": "confirmed"}), &blocks), None);
        assert_eq!(footnote(&json!(null), &blocks), None);
        let same = json!({"hint": "Read the window again."});
        assert_eq!(footnote(&same, &blocks), None);
    }

    #[test]
    fn long_text_is_cut_by_characters_across_all_blocks() {
        let picture = json!({"type": "image", "blob": "sha256:0"});
        let mut blocks = vec![
            text(&"字".repeat(TEXT_LIMIT - 10)),
            text(&"😀".repeat(30)),
            picture.clone(),
            text("last"),
        ];
        shorten(&mut blocks);
        assert_eq!(blocks.len(), 3, "截断以后的文字段去掉，图片留着");
        let second = blocks[1]["text"].as_str().unwrap();
        assert!(second.starts_with(&"😀".repeat(10)));
        assert!(!second.starts_with(&"😀".repeat(11)));
        // 一共 30020 个字符加上最后那段 4 个，超出 24 个。
        assert!(
            second.contains(&format!("24 of {} characters left out", TEXT_LIMIT + 24)),
            "{second}"
        );
        assert_eq!(blocks[2], picture);
    }

    #[test]
    fn text_at_the_limit_stays_whole() {
        let whole = "中".repeat(TEXT_LIMIT);
        let mut blocks = vec![text(&whole)];
        shorten(&mut blocks);
        assert_eq!(blocks, [text(&whole)]);
    }
}
