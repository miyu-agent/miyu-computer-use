//! 把 MCP 的结果换成交给 AI 的内容。取 `content`：文字原样、图片存成 blob。`structuredContent` 大半是同样的内容
//! 换成 JSON 再说一遍（控件列表整份都在里面），只从里面取文字没有说到的那两样，见 [`footnote`]。

use miyu_ext::{Core, Reply};
use serde_json::{Value, json};

use crate::blob;

/// 一次结果最多交多少个字符的文字，所有段加在一起算。
pub(crate) const TEXT_LIMIT: usize = 30_000;

/// 一次 `tools/call` 的结果换成工具的回答。`isError` 为真的作为失败交回。
pub(crate) fn reply(core: &Core, result: &Value) -> Reply {
    let failed = result["isError"] == true;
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
    shorten(&mut blocks);
    if blocks.is_empty() {
        blocks.push(text("Done. Cua Driver returned no text."));
    }
    // 截断以后才加：控件列表再长，这一句也不能丢。
    if let Some(note) = footnote(&result["structuredContent"], &blocks) {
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

/// Cua 只写在 `structuredContent` 里、AI 又必须知道的话：效果没有核实（文字只说 `Typed 3 character(s)`，看上去像成功了），和它给的
/// 提示（例如切到前台要先得到用户允许，文字却只说切到前台重试）。文字里已经有的不重复。
fn footnote(structured: &Value, blocks: &[Value]) -> Option<String> {
    let unsure = match structured["effect"].as_str() {
        Some("unverifiable") => "Effect not verified.",
        Some("suspected_noop") => "This probably had no effect.",
        _ => "",
    };
    let hint = structured["hint"].as_str().unwrap_or_default().trim();
    let said = blocks
        .iter()
        .filter_map(|block| block["text"].as_str())
        .any(|text| text.contains(hint));
    let hint = if said { "" } else { hint };
    let note = format!("{unsure} {hint}");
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

    use super::{TEXT_LIMIT, footnote, shorten, text};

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
