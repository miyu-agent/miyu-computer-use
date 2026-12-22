//! 把图片交给核心存成 blob，换回能放进工具结果的图片块。

use miyu_ext::{Core, CoreError};
use serde_json::{Value, json};

/// 一次最多交多少个 base64 字符。一块最多 512 KiB，3 个字节是 4 个字符，所以按 4 的倍数切，每一块单独解得开。
const PIECE: usize = 512 * 1024 / 3 * 4;

/// 存一张图，`data` 是 base64。小的一次交完；大的分块，因为和核心之间一行最长 1 MiB，屏幕大的截图放不下。
///
/// 出错时交回原因。
pub(crate) fn image(core: &Core, data: &str, media_type: &str) -> Result<Value, String> {
    let name = format!(
        "screenshot.{}",
        match media_type {
            "image/jpeg" => "jpg",
            "image/webp" => "webp",
            "image/gif" => "gif",
            _ => "png",
        }
    );
    let stored = if data.len() <= PIECE {
        core.call("blob.put", json!({"name": name, "data": data}))
    } else {
        in_pieces(core, data, &name)
    }
    .map_err(|error| error.to_string())?;
    let mut block = json!({
        "type": "image",
        "blob": stored["blob"],
        "media_type": stored["media_type"].as_str().unwrap_or(media_type),
    });
    for side in ["width", "height"] {
        if let Some(pixels) = stored.get(side) {
            block[side] = pixels.clone();
        }
    }
    Ok(block)
}

fn in_pieces(core: &Core, data: &str, name: &str) -> Result<Value, CoreError> {
    let opened = core.call(
        "blob.open",
        json!({"name": name, "size": decoded_len(data)}),
    )?;
    let upload = &opened["upload"];
    let mut offset = 0;
    let mut rest = data;
    while !rest.is_empty() {
        // base64 只有 ASCII，按字节切不会切坏；混进了别的字符的，整份交给核心去拒绝。
        let (piece, left) = rest
            .split_at_checked(PIECE.min(rest.len()))
            .unwrap_or((rest, ""));
        core.call(
            "blob.write",
            json!({"upload": upload, "offset": offset, "data": piece}),
        )?;
        offset += decoded_len(piece);
        rest = left;
    }
    core.call("blob.close", json!({"upload": upload}))
}

/// 一段 base64 解开以后有几个字节。
fn decoded_len(data: &str) -> usize {
    let padding = data.bytes().rev().take_while(|byte| *byte == b'=').count();
    (data.len() / 4 * 3).saturating_sub(padding)
}

#[cfg(test)]
mod tests {
    use super::{PIECE, decoded_len};

    #[test]
    fn lengths_match_what_base64_decodes_to() {
        for (text, bytes) in [
            ("", 0),
            ("YQ==", 1),
            ("YWI=", 2),
            ("YWJj", 3),
            ("YWJjZA==", 4),
        ] {
            assert_eq!(decoded_len(text), bytes, "{text}");
        }
        assert_eq!(PIECE % 4, 0, "切在 4 的倍数上，每一块单独解得开");
        const { assert!(PIECE / 4 * 3 <= 512 * 1024, "核心一块最多收 512 KiB") };
    }
}
