use serde_json::{Map, Value, json};

use super::{DESCRIPTION, SUMMARY, arguments, rows_only, summary};

#[test]
fn the_description_keeps_to_three_sentences() {
    let sentences = DESCRIPTION.matches(". ").count() + 1;
    assert!(sentences <= 3, "{sentences} 句");
    assert!(DESCRIPTION.is_ascii(), "给模型看的说明写英文");
}

#[test]
fn arguments_may_be_an_object_text_or_missing() {
    let want: Map<String, Value> = [("text".to_string(), json!("你好"))].into_iter().collect();
    assert_eq!(arguments(&json!({"text": "你好"})), Ok(want.clone()));
    assert_eq!(arguments(&json!(" {\"text\": \"你好\"} ")), Ok(want));
    for empty in [json!(null), json!(""), json!("  "), json!({}), json!("{}")] {
        assert_eq!(arguments(&empty), Ok(Map::new()), "{empty}");
    }
    for wrong in [json!([1]), json!(3), json!("[1]"), json!("click it")] {
        let why = arguments(&wrong).expect_err("不是对象");
        assert!(why.contains("must be a JSON object"), "{why}");
    }
}

#[test]
fn a_window_is_read_without_a_picture_unless_asked() {
    let after = |args: Value| {
        let mut args = args.as_object().cloned().unwrap();
        rows_only(&mut args);
        Value::Object(args)
    };
    assert_eq!(
        after(json!({"pid": 1})),
        json!({"pid": 1, "include_screenshot": false})
    );
    assert_eq!(
        after(json!({"include_screenshot": null})),
        json!({"include_screenshot": false})
    );
    for asked in [true, false] {
        let args = json!({"include_screenshot": asked});
        assert_eq!(after(args.clone()), args, "写了的不动");
    }
    let only = json!({"include_accessibility_tree": false});
    assert_eq!(after(only.clone()), only, "只要截图的不补");
}

#[test]
fn a_summary_is_the_first_sentence_and_stays_short() {
    assert_eq!(
        summary("Type via AT-SPI or key events. Foreground input can change focus."),
        "Type via AT-SPI or key events."
    );
    assert_eq!(
        summary("Click a thing, e.g. a button. `count` repeats it."),
        "Click a thing, e.g. a button."
    );
    assert_eq!(summary("First line\nsecond line. More"), "First line");
    assert_eq!(summary(""), "");
    let long = summary(&"长".repeat(SUMMARY + 40));
    assert_eq!(long.chars().count(), SUMMARY + 1);
    assert!(long.ends_with('…'));
}
