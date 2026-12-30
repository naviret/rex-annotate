use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use super::*;
use crate::store::SeenBlock;
use crate::system::rex::seen_block;

const BLOCK: &str = "block:01a25b89-ba6c-7789-a541-dce7b2190cc8";

/// The block and its window from a block's record, as Rex and the Lua module give it.
fn seen(record: &Value) -> SeenBlock {
    seen_block(BLOCK, record.as_object().unwrap())
}

fn block_of(record: Value) -> Block {
    seen(&record).block
}

/// The name of a window from its part of a block's record.
fn name_of_window(record: &Value) -> String {
    let SeenBlock { block, window, .. } = seen(&json!({"window": record}));
    window_name(Some(&window), block.window.as_deref())
}

fn session(v: Value) -> Session {
    serde_json::from_value(v).unwrap()
}

#[test]
fn short_ids() {
    assert_eq!(short_id(BLOCK), "190cc8");
    assert_eq!(short_id(""), "?");
}

#[test]
fn block_name_rules() {
    assert_eq!(
        block_name(Some(&block_of(json!({"label": "claude", "title": "t"}))), BLOCK),
        "claude"
    );
    assert_eq!(
        block_name(
            Some(&block_of(json!({"label": "shell", "title": "vim main.py"}))),
            BLOCK
        ),
        "vim main.py"
    );
    assert_eq!(
        block_name(Some(&block_of(json!({"label": "shell", "title": "  "}))), BLOCK),
        "190cc8"
    );
    assert_eq!(block_name(None, BLOCK), "190cc8");
}

#[test]
fn window_name_rules() {
    let w = |v: Value| name_of_window(&v);
    assert_eq!(w(json!({"label": "api", "index": 3})), "api");
    assert_eq!(w(json!({"label": "Window 99a11f28", "index": 2})), "tab 2");
    assert_eq!(w(json!({"label": "", "index": 1})), "tab 1");
    assert_eq!(
        w(json!({"label": "Window 99a11f28", "id": "window:01a25b89-ba8e-791c-86e2-7aa6e8b49aa3"})),
        "window b49aa3"
    );
    assert_eq!(window_name(None, None), "window ?");
}

#[test]
fn session_name_and_location() {
    let s = session(json!({"id": "session:01a25b89-ba6c-75d4-b01a-eea06f9f134e", "label": "gentle-marsh"}));
    let b = seen(&json!({"label": "shell", "title": "", "window": {"label": "Window 1", "index": 1}}));
    assert_eq!(
        location(&s, Some(&b.window), Some(&b.block), "block:x-190cc8"),
        "gentle-marsh / tab 1 / 190cc8"
    );
    assert_eq!(session_name(&session(json!({"id": s.id, "label": ""}))), "9f134e");
}

#[test]
fn tilde_rules() {
    assert_eq!(tilde("/h/u/projects/api", "/h/u"), "~/projects/api");
    assert_eq!(tilde("/h/u", "/h/u"), "~");
    assert_eq!(tilde("/h/other/x", "/h/u"), "/h/other/x");
    assert_eq!(tilde("", "/h/u"), "");
}

/// A label, title or window of the wrong JSON type counts as missing.
#[test]
fn values_that_are_not_strings_count_as_missing() {
    let b = seen(&json!({"label": 5, "title": ["x"], "window": "tab"}));
    assert_eq!(block_name(Some(&b.block), BLOCK), "190cc8");
    assert_eq!(
        location(&Session::default(), Some(&b.window), Some(&b.block), BLOCK),
        "? / window ? / 190cc8"
    );
    assert_eq!(name_of_window(&json!({"label": null, "index": true})), "window ?");
}

#[test]
fn tab_index_is_a_whole_number_of_at_least_one() {
    let w = |index: Value| name_of_window(&json!({"label": "Window 1", "index": index}));
    assert_eq!(w(json!(2)), "tab 2");
    for index in json!([0, -1, 2.5, 2.0, "3", true, null]).as_array().unwrap() {
        assert_eq!(w(index.clone()), "window ?", "index {index}");
    }
    assert_eq!(name_of_window(&json!({"label": "Window 1"})), "window ?");
}

#[test]
fn names_are_trimmed_of_unicode_whitespace() {
    let b = block_of(json!({"label": "\u{a0}\u{3000}", "title": "\tvim main.py\u{a0}"}));
    assert_eq!(block_name(Some(&b), BLOCK), "vim main.py");
    let s = session(json!({"id": "session:x", "label": " gentle-marsh\n"}));
    assert_eq!(session_name(&s), "gentle-marsh");
    // Control separators and zero-width spaces aren't whitespace, so they stay.
    let s = session(json!({"id": "session:x", "label": "\x1fgm\u{200b}"}));
    assert_eq!(session_name(&s), "\x1fgm\u{200b}");
}

fn arg_str(v: &Value) -> &str {
    v.as_str().unwrap()
}

/// Every case in the fixture names/cases.json gives its recorded output.
#[test]
fn names_match_the_fixture_cases() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/names/cases.json");
    let cases: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    let record = |v: &Value| v.is_object().then(|| seen(v));
    let mut checked = 0;
    for (function, cases) in cases.as_object().unwrap() {
        for case in cases.as_array().unwrap() {
            let a = case["args"].as_array().unwrap();
            let got = match function.as_str() {
                "short_id" => short_id(arg_str(&a[0])),
                "block_name" => block_name(record(&a[0]).map(|b| b.block).as_ref(), arg_str(&a[1])),
                "window_name" => name_of_window(&a[0]),
                "session_name" => session_name(&session(a[0].clone())),
                "tilde" => tilde(arg_str(&a[0]), arg_str(&a[1])),
                "location" => {
                    let b = record(&a[1]);
                    let (window, block) = (b.as_ref().map(|b| &b.window), b.as_ref().map(|b| &b.block));
                    location(&session(a[0].clone()), window, block, arg_str(&a[2]))
                }
                other => panic!("no case runner for {other}"),
            };
            assert_eq!(got, case["out"].as_str().unwrap(), "{function}{}", case["args"]);
            checked += 1;
        }
    }
    assert!(checked > 40, "only {checked} cases");
}
